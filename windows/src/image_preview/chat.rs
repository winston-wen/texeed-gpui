//! Resolve Markdown destinations in AI answers without exposing credentials,
//! private-network endpoints or arbitrary files to model-generated markup.
use super::*;
use crate::markdown::picture;
use std::{
    net::{IpAddr, ToSocketAddrs},
    time::Duration,
};
use url::Url;

fn location(root: &Path, uri: &str) -> Option<Location> {
    if let Ok(url) = Url::parse(uri)
        && matches!(url.scheme(), "http" | "https")
    {
        return web(&url).then_some(Location::Remote(url));
    }
    let path = picture::resolve(root, uri)?;
    let relative = path.strip_prefix(root).ok()?;
    if !picture::supported(&path) || relative.components().any(|p|!matches!(p,std::path::Component::Normal(n) if n.to_str().is_some_and(safe_path::checked_name))) {
        return None
    }
    Some(Location::Project(path))
}

fn web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host().is_some_and(|host| match host {
            url::Host::Domain(s) => {
                s.contains('.') && !s.trim_end_matches('.').ends_with(".localhost")
            }
            url::Host::Ipv4(ip) => public(ip.into()),
            url::Host::Ipv6(ip) => public(ip.into()),
        })
}
fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            a != 0
                && a < 224
                && !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
                )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff) | (0x2001, 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}
pub(super) fn fetch(mut url: Url) -> Option<Vec<u8>> {
    // Check the actual connection addresses, including each redirect. A
    // separate client keeps conversation credentials out of image loads.
    for _ in 0..5 {
        if !web(&url) {
            return None;
        }
        let domain = url.host_str()?;
        let mut client = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none());
        if let Some(name) = url.domain() {
            let ips = (name, url.port_or_known_default()?)
                .to_socket_addrs()
                .ok()?
                .collect::<Vec<_>>();
            if ips.is_empty() || ips.iter().any(|addr| !public(addr.ip())) {
                return None;
            }
            client = client.resolve_to_addrs(domain, &ips);
        }
        let response = client.build().ok()?.get(url.clone()).send().ok()?;
        if response.status().is_redirection() {
            let next = url
                .join(response.headers().get("location")?.to_str().ok()?)
                .ok()?;
            if url.scheme() == "https" && next.scheme() != "https" {
                return None;
            }
            url = next;
            continue;
        }
        if !response.status().is_success()
            || response.content_length().is_some_and(|n| n > BYTE_LIMIT)
        {
            return None;
        }
        let mut bytes = Vec::new();
        response.take(BYTE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
        return (bytes.len() as u64 <= BYTE_LIMIT).then_some(bytes);
    }
    None
}
pub(crate) fn resolver(
    root: PathBuf,
) -> impl Fn(&SharedUri) -> ImageSource + Send + Sync + 'static {
    move |uri| {
        let path = location(&root, uri);
        ImageSource::Custom(Arc::new(move |w, cx| {
            let failure = || ImageCacheError::Other(Arc::new(anyhow::anyhow!("图片不可用")));
            let Some(path) = &path else {
                return Some(Err(failure()));
            };
            Some(
                lookup(path.clone(), w, cx)?
                    .map(|pic| pic.image)
                    .ok_or_else(failure),
            )
        }))
    }
}
pub(crate) fn label(raw: &str) -> Option<String> {
    if !raw.starts_with("![") {
        return None;
    }
    let pic = picture::scan(raw).pop()?;
    (pic.range == (0..raw.len())).then(|| format!("[图片] {}", pic.alt).trim_end().to_owned())
}
pub(crate) fn clicked(
    root: &Path,
    text: &str,
    range: std::ops::Range<usize>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    if !text.get(range.clone()).is_some_and(|s| s.starts_with("![")) {
        return false;
    }
    let Some(pic) = picture::scan(text).into_iter().find(|p| p.range == range) else {
        return false;
    };
    let Some(path) = location(root, &pic.url) else {
        return false;
    };
    let Some(Some(picture)) = w.get_asset::<Decoded>(&path, cx) else {
        return false;
    };
    open(picture, pic.alt, w, cx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn resolve_images_without_ambient_access() {
        let root = Path::new(r"C:\project");
        for uri in [
            "file:///C:/unrelated/other.svg",
            r"..\x.png",
            "%2e%2e/file.png",
            "//host/share/img.png",
            "http://localhost/p",
            "http://127.1/p",
            "https://[::ffff:a00:1]/a",
            "http://169.254.169.254/latest",
            "https://user@host.org/a",
            "https://host.org:9090/p",
            "file:test.tex",
        ] {
            assert!(location(root, uri).is_none(), "{uri}");
        }
        assert_eq!(
            location(root, "图/a%20b.png"),
            Some(Location::Project(root.join("图/a b.png")))
        );
        assert!(matches!(
            location(root, "https://example.com/picture"),
            Some(Location::Remote(_))
        ));
        assert_eq!(label("![甲 图](p.png)").unwrap(), "[图片] 甲 图");
        assert_eq!(label("![甲 图](p.png)文字"), None);
    }
}

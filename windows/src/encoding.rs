use anyhow::{Context, Result, ensure};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
}
impl Encoding {
    fn prefix(self) -> &'static [u8] {
        match self {
            Self::Utf8 => &[],
            Self::Utf8Bom => b"\xef\xbb\xbf",
            Self::Utf16Le => b"\xff\xfe",
            Self::Utf16Be => b"\xfe\xff",
            Self::Utf32Le => b"\xff\xfe\x00\x00",
            Self::Utf32Be => b"\x00\x00\xfe\xff",
        }
    }
    pub fn decode(bytes: &[u8]) -> Result<(Self, String)> {
        use Encoding::*;
        // UTF-32LE and UTF-16LE share the first two bytes.
        let encoding = [Utf32Le, Utf32Be, Utf16Le, Utf16Be, Utf8Bom]
            .into_iter()
            .find(|e| bytes.starts_with(e.prefix()))
            .unwrap_or(Utf8);
        let payload = &bytes[encoding.prefix().len()..];
        let text = match encoding {
            Utf8 | Utf8Bom => std::str::from_utf8(payload)?.to_owned(),
            Utf16Le | Utf16Be => {
                let (units, rem) = payload.as_chunks::<2>();
                ensure!(rem.is_empty(), "UTF-16 文稿不完整");
                let decode = if encoding == Utf16Le {
                    u16::from_le_bytes
                } else {
                    u16::from_be_bytes
                };
                char::decode_utf16(units.iter().copied().map(decode))
                    .collect::<Result<String, _>>()?
            }
            Utf32Le | Utf32Be => {
                let (units, rem) = payload.as_chunks::<4>();
                ensure!(rem.is_empty(), "UTF-32 文稿不完整");
                let decode = if encoding == Utf32Le {
                    u32::from_le_bytes
                } else {
                    u32::from_be_bytes
                };
                units
                    .iter()
                    .copied()
                    .map(decode)
                    .map(char::from_u32)
                    .collect::<Option<String>>()
                    .context("无效的 UTF-32 文稿")?
            }
        };
        ensure!(
            !text.contains('\0'),
            "文件包含二进制内容或使用不支持的文本编码。"
        );
        Ok((encoding, text))
    }
    pub fn encode(self, text: &str) -> Vec<u8> {
        use Encoding::*;
        let mut bytes = self.prefix().to_vec();
        match self {
            Utf8 | Utf8Bom => bytes.extend_from_slice(text.as_bytes()),
            Utf16Le => bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes)),
            Utf16Be => bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes)),
            Utf32Le => bytes.extend(text.chars().flat_map(|c| (c as u32).to_le_bytes())),
            Utf32Be => bytes.extend(text.chars().flat_map(|c| (c as u32).to_be_bytes())),
        }
        bytes
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Document;
    #[test]
    fn saves_keep_unicode_and_newline_format() -> Result<()> {
        use Encoding::*;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a.md");
        for encoding in [Utf8, Utf8Bom, Utf16Le, Utf16Be, Utf32Le, Utf32Be] {
            let input = encoding.encode("A🌱\r\n文字\r\n");
            std::fs::write(&file, &input)?;
            let mut d = Document::load(&file)?;
            assert_eq!(d.text, "A🌱\n文字\n");
            crate::storage::save_batch(dir.path(), [(&mut d, "A🌱\n下一行\n".into())])?;
            assert_eq!(std::fs::read(&file)?, encoding.encode("A🌱\r\n下一行\r\n"));
        }
        Ok(())
    }
    #[test]
    fn rejects_malformed_text() {
        for bytes in [
            b"\xff\xfe\x01".as_slice(),
            b"\0abc",
            b"\xfe\xff\xd8\x00",
            b"\x00\x00\xfe\xff\x00\x11\x00\x00",
            b"\x80",
        ] {
            assert!(Encoding::decode(bytes).is_err())
        }
    }
}

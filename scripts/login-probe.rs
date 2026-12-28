let params=url.query_pairs().collect::<std::collections::HashMap<_,_>>();
let callback=url::Url::parse(&params["redirect_uri"]).unwrap();
assert_eq!(callback.host_str(),Some("127.0.0.1"));
assert_eq!(callback.path(),"/auth/callback");
assert_eq!(params["code_challenge_method"],"S256");
assert!(!params.contains_key("code_verifier"));
let file=storage::home().join("denied-callback.txt");
let _=std::fs::write(file,format!("{callback}?state={}&error=access_denied",params["state"]));
let _=cx;

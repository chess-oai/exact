use super::*;

#[test]
fn redacted_strips_url_credentials_and_data_payloads() {
    let with_query = "https://alice:s3cr3t@cdn.example/a.png?sig=tok";
    assert_eq!(
        redacted(&format!("image {with_query}: gone"), with_query),
        "image https://cdn.example/a.png: gone"
    );
    let plain = "https://alice:s3cr3t@cdn.example/a.png";
    assert_eq!(
        redacted(&format!("image {plain}: gone"), plain),
        "image https://cdn.example/a.png: gone"
    );
    let data_uri = "data:image/png;base64,SECRET_PAYLOAD";
    assert_eq!(
        redacted(&format!("image {data_uri}: gone"), data_uri),
        "image data:: gone"
    );
}

#[test]
fn refused_redirect_redacts_data_payload_and_credentials() {
    let origin = serve(|path, _| match path {
        "/data" => Answer::Redirect("data:image/png;base64,SECRET_BASE64_PAYLOAD".into()),
        _ => Answer::Redirect("ftp://alice:s3cr3t@cdn.example/secret.png?sig=1#frag".into()),
    });
    let downloads = bounded();
    for (path, expected, forbidden) in [
        ("/data", "a redirect to data:", "SECRET_BASE64_PAYLOAD"),
        (
            "/cred",
            "a redirect to ftp://cdn.example/secret.png",
            "s3cr3t",
        ),
    ] {
        let err = fetched(&downloads, &format!("{origin}{path}")).unwrap_err();
        assert_eq!(err.message, expected);
        assert!(!err.message.contains(forbidden), "{}", err.message);
    }
}

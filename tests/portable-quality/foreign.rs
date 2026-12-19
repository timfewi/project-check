fn configure() {
    // ruleid: rust-no-disabled-tls-verification
    let _ = client.danger_accept_invalid_certs(true);
    // ruleid: rust-no-disabled-tls-verification
    let _ = client.danger_accept_invalid_hostnames(true);
    // ok: rust-no-disabled-tls-verification
    let _ = client.danger_accept_invalid_certs(false);
    // ok: rust-no-disabled-tls-verification
    let _ = client.danger_accept_invalid_hostnames(false);
}

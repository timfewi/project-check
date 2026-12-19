package fixture

import "crypto/tls"

// ruleid: go-no-disabled-tls-verification
var insecure = &tls.Config{ServerName: "example.invalid", InsecureSkipVerify: true}
// ok: go-no-disabled-tls-verification
var verified = &tls.Config{InsecureSkipVerify: false}
// ok: go-no-disabled-tls-verification
var custom = CustomConfig{InsecureSkipVerify: true}

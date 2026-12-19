import tls from "node:tls";
// ruleid: javascript-no-disabled-tls-verification
process.env["NODE_TLS_REJECT_UNAUTHORIZED"] = "0";
// ruleid: javascript-no-disabled-tls-verification
tls.connect({port: 443, rejectUnauthorized: false});
// ok: javascript-no-disabled-tls-verification
tls.connect({port: 443, rejectUnauthorized: true});
// ok: javascript-no-disabled-tls-verification
const options: object = {rejectUnauthorized: false};

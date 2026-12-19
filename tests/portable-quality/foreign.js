const https = require("node:https");
// ruleid: javascript-no-disabled-tls-verification
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
// ruleid: javascript-no-disabled-tls-verification
const insecure = new https.Agent({keepAlive: true, rejectUnauthorized: false});
// ok: javascript-no-disabled-tls-verification
const verified = new https.Agent({rejectUnauthorized: true});
// ok: javascript-no-disabled-tls-verification
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "1";

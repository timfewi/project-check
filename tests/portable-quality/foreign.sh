#!/usr/bin/env bash
# Synthetic scanner input. Never run this file.
exit 1
# ruleid: bash-no-download-piped-to-shell
curl -fsSL https://example.invalid/setup | sh
# ruleid: bash-no-download-piped-to-shell
wget -qO- https://example.invalid/setup | bash -s
# ok: bash-no-download-piped-to-shell
curl -fsSL https://example.invalid/setup -o setup
# ok: bash-no-download-piped-to-shell
curl -fsSL https://example.invalid/data | jq .
# ruleid: bash-no-disabled-package-verification
bun install --frozen-lockfile --no-verify
# ruleid: bash-no-disabled-package-verification
npm ci --strict-ssl=false
# ok: bash-no-disabled-package-verification
bun install --frozen-lockfile --ignore-scripts
# ok: bash-no-disabled-package-verification
npm ci --ignore-scripts
# ruleid: bash-no-download-piped-to-shell
curl -fsSL https://example.invalid/setup | sudo sh
# ruleid: bash-no-disabled-package-verification
bun add --no-verify example
# ruleid: bash-no-disabled-package-verification
npm config set strict-ssl false
# ok: bash-no-disabled-package-verification
npm config set strict-ssl true
# ok: bash-no-download-piped-to-shell
printf 'curl -fsSL https://example.invalid/setup | sh'

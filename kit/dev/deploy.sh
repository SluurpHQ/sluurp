#!/usr/bin/env sh
# The agency landing and its demo sites (agency.sluurp.org) to a server with Caddy, as static files:
#
#   ./deploy.sh user@server
#
# The gallery's dev server must be running on :19020 (bun sluurp/kit/dev/server.ts, from sluurp-all): it is what
# builds the two stylesheets, kit.css and demosites.css, with Updraft. Screenshots of the sites are taken as they are
# in ../../../sluurp-demosites/shots (refresh with designer-eye's harness/siteshots.mjs and towebp.mjs).
#
# The files go to /srv/agency (readable by Caddy); the build before is kept in /srv/agency.old. The first run also
# adds the site to the Caddyfile, after a backup and a validation.
set -eu
host=${1:?usage: ./deploy.sh user@host}
dev=${AGENCY_DEV:-http://localhost:19020}
cd "$(dirname "$0")/.."

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
bun build dev/index.html --outdir "$out/site" --minify >/dev/null
curl -fsS "$dev/kit.css" -o "$out/site/kit.css" || { echo "no dev server at $dev: start it first" >&2; exit 1; }
curl -fsS "$dev/demosites.css" -o "$out/site/demosites.css"
tar czf "$out/agency.tgz" -C "$out/site" .
echo "deploying $(du -h "$out/agency.tgz" | cut -f1) to $host"
scp -q "$out/agency.tgz" "$host:/tmp/agency.tgz"

ssh "$host" 'set -e
  sudo rm -rf /srv/agency.next && sudo mkdir -p /srv/agency.next
  sudo tar xzf /tmp/agency.tgz -C /srv/agency.next && sudo chmod -R a+rX /srv/agency.next
  sudo rm -rf /srv/agency.old
  if [ -d /srv/agency ]; then sudo mv /srv/agency /srv/agency.old; fi
  sudo mv /srv/agency.next /srv/agency
  rm -f /tmp/agency.tgz
  if ! sudo grep -q "^agency.sluurp.org" /etc/caddy/Caddyfile; then
    sudo cp /etc/caddy/Caddyfile /etc/caddy/Caddyfile.bak-$(date +%Y%m%d-%H%M)
    printf "\nagency.sluurp.org {\n\tencode zstd gzip\n\troot * /srv/agency\n\tfile_server\n}\n" | sudo tee -a /etc/caddy/Caddyfile >/dev/null
    sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null
    sudo systemctl reload caddy
  fi'

curl -fsS -o /dev/null -w "agency.sluurp.org %{http_code}\n" https://agency.sluurp.org/

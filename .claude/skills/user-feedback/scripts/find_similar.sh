#!/usr/bin/env bash
# Lists open and closed issues matching the given words, to avoid duplicates.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: find_similar.sh <words...>" >&2; exit 2; }
gh api -X GET search/issues -f q="repo:Notafbihoneypot/Fed-wallet is:issue $*" \
  --jq '.items[] | "#\(.number) [\(.state)] \(.title)  \(.html_url)"'

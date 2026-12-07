#!/usr/bin/env bash
# Files a public issue. Read the body for private data first: the repository is public.
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: file_issue.sh <title> <body-file> [label]" >&2; exit 2; }
title=$1 body=$2 label=${3:-}
args=(-X POST -f "title=$title" -F "body=@$body")
[ -n "$label" ] && args+=(-f "labels[]=$label")
gh api repos/Notafbihoneypot/Fed-wallet/issues "${args[@]}" --jq '.html_url'

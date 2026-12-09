#!/usr/bin/env bash
# Stampa le note di una versione prese dal CHANGELOG, per il testo della release su GitHub.
# Le righe di continuazione di una voce (rientrate di due spazi) vengono unite alla voce:
# GitHub mostra gli a capo del testo di una release come a capo veri.
#
# Uso: scripts/release-notes.sh 0.2.14 [CHANGELOG.md]
# Accetta anche v0.2.14 e v0.2.14-test: il suffisso dopo il trattino viene ignorato.
# Esce con 1 se nel CHANGELOG manca la sezione "## <versione>" o se è vuota.
set -euo pipefail

version="${1:?Uso: scripts/release-notes.sh <versione> [CHANGELOG.md]}"
version="${version#v}"
version="${version%%-*}"
changelog="${2:-CHANGELOG.md}"

notes=$(awk -v v="$version" '
  /^## / {
    if (found) exit
    if ($2 == v) found = 1
    next
  }
  !found { next }
  /^  [^ ]/ && line != "" { sub(/^ +/, ""); line = line " " $0; next }
  { if (started || line != "") print line; if (line != "") started = 1; line = $0 }
  END { if (line != "") print line }
' "$changelog")

if [ -z "${notes//[[:space:]]/}" ]; then
  echo "Nel $changelog non c'è la sezione ## $version, o è vuota." >&2
  exit 1
fi
printf '%s\n' "$notes"

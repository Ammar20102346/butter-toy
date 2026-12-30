#!/usr/bin/env bash
# Run with bash tests/bash-completion.bash. No running toy required.
set -e
source "$(dirname "$0")/../contrib/completions/butter-toy.bash"

# Global filename mode appends a slash when a command or skin names a directory.
if [[ $(complete -p butter-toy) == *"-o filenames"* ]]; then
    echo 'Only output paths should use filename completion' >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -f "$tmp/sample file.png"; rmdir "$tmp"' EXIT
cd "$tmp"
touch 'sample file.png'

check() {
    local expected=$1
    shift
    COMP_WORDS=(butter-toy "$@")
    COMP_CWORD=$#
    _butter_toy || :
    if [[ ${#COMPREPLY[@]} != 1 || ${COMPREPLY[0]} != "$expected" ]]; then
        printf 'Unexpected completion for %s: %s\n' "$*" "${COMPREPLY[*]}" >&2
        exit 1
    fi
}

for separator in space equals; do
    sep=()
    if [[ $separator == equals ]]; then sep=('='); fi
    check classic run --skin "${sep[@]}" cl
    check persistent toggle --mode "${sep[@]}" per
    check whirl preview --state "${sep[@]}" wh
    check 'sample file.png' preview --out "${sep[@]}" sam
    check 'sample file.png' preview -o "${sep[@]}" sam
done
check next skin ne
check --menu preview --me
check --mode run --mo

# With '=' removed from word breaks, Readline replaces the entire word.
COMP_WORDBREAKS=${COMP_WORDBREAKS//=/}
check --skin=classic run --skin=cl
check '--out=sample file.png' preview --out=sam

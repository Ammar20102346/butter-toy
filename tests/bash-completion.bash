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
trap 'rm -f "$tmp/sample file.png" "$tmp/subdir/sample nested.png"; rmdir "$tmp/subdir/nested" "$tmp/subdir" "$tmp"' EXIT
cd "$tmp"
touch 'sample file.png'
mkdir -p subdir/nested
touch 'subdir/sample nested.png'
HOME=$PWD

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
    check 'sample nested.png' preview --out "${sep[@]}" 'subdir/"sam'
    check 'sample nested.png' preview -o "${sep[@]}" "subdir/'sam"
    check nested/ preview --out "${sep[@]}" 'subdir/"nes'
    check nested/ preview -o "${sep[@]}" "subdir/'nes"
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

check 'sample nested.png' preview '--out=subdir/"sam'
check --out=subdir/ preview --out=sub
check -o=subdir/ preview -o=sub
check '~/sample file.png' preview --out '~/sam'

# Exercise the Bash 3 fallback without depending on Readline's dequoting.
_butter_toy_quote_path '"sample fi' 'sample file.png'
[[ $REPLY == 'sample file.png' ]]
_butter_toy_quote_path "'sample fi" 'sample file.png'
[[ $REPLY == 'sample file.png' ]]
_butter_toy_quote_path '~/sam' '~/sample file.png'
[[ $REPLY == '~/sample\ file.png' ]]

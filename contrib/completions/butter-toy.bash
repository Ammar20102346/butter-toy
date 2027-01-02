# Bash 3 has no compopt. Escape only what is special in the current quote.
_butter_toy_quote_path() {
    local file=$2
    case $1 in
        \"*)
            file=${file//\\/\\\\}
            file=${file//\"/\\\"}
            file=${file//\$/\\\$}
            file=${file//\`/\\\`} ;;
        \'*) file=${file//\'/\'\\\'\'} ;;
        '~/'*) printf -v file '~/%q' "${file:2}" ;;
        *) printf -v file '%q' "$file" ;;
    esac
    REPLY=$file
}

_butter_toy() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD-1]}
    local command=${COMP_WORDS[1]} choices prefix=
    COMPREPLY=()
    if (( COMP_CWORD == 1 )); then
        choices='run toggle summon wake hide rest dismiss quit exit status skin mute unmute toggle-mute mode preview help version -h --help -V --version'
    elif (( COMP_CWORD == 2 )) && [[ $command != run && $command != toggle && $command != preview ]]; then
        case $command in
            skin) choices='classic minimal melty next prev previous' ;;
            mute) choices='on off toggle true false 1 0' ;;
            mode) choices='on-demand persistent' ;;
            *) return 0 ;;
        esac
    else
        # Bash may split --key=value into three words or keep it intact.
        if [[ $prev == '=' ]] && (( COMP_CWORD >= 4 )); then
            prev=${COMP_WORDS[COMP_CWORD-2]}
        elif [[ $cur == '=' ]]; then
            cur=
        elif [[ $cur == -*=* ]]; then
            prev=${cur%%=*}
            cur=${cur#*=}
            [[ $COMP_WORDBREAKS == *'='* ]] || prefix="$prev="
        fi
        case $prev in
            --skin) choices='classic minimal melty' ;;
            --mode) choices='on-demand persistent' ;;
            --state) choices='idle press drag fly rest waking happy jelly whirl menu' ;;
            --out|-o)
                local file path REPLY fallback=false retained= lookup=$cur
                # In subdir/"sam, Readline keeps subdir/ outside the replacement.
                case $cur in
                    */\"*\"*|*/\'*\'*) ;; # Already closed.
                    */\"*|*/\'*)
                        retained=${cur%%[\"\']*}
                        cur=${cur#"$retained"}
                        lookup=$retained${cur:1} ;;
                esac
                # Readline replaces only the text inside an open quote.
                case $cur in \"*|\'*) prefix= ;; esac
                if [[ $- == *i* ]] && ! compopt -o filenames 2>/dev/null; then
                    fallback=true
                fi
                while IFS= read -r file; do
                    path=$file
                    [[ $path == '~/'* ]] && path=$HOME/${path:2}
                    # Readline cannot stat replies with an option prefix or a trimmed directory.
                    if [[ -d $path && ( -n $prefix || -n $retained || $fallback == true ) ]]; then
                        file=${file%/}/
                        if [[ $- == *i* && $fallback == false ]]; then
                            compopt -o nospace
                        fi
                    fi
                    file=${file#"$retained"}
                    if [[ $fallback == true ]]; then
                        _butter_toy_quote_path "$cur" "$file"
                        file=$REPLY
                    fi
                    COMPREPLY+=("$prefix$file")
                done < <(compgen -f -- "$lookup")
                return 0 ;;
            --volume|--idle-tuck|--output) return 0 ;;
            *)
                case $command in
                    run|toggle) choices='--mode --skin --muted --no-sound --sound --volume --idle-tuck --output --awake' ;;
                    preview) choices='--skin --state --menu --out -o' ;;
                    *) return 0 ;;
                esac ;;
        esac
    fi
    COMPREPLY=( $(compgen -P "$prefix" -W "$choices" -- "$cur") )
    if [[ $- == *i* && ${#COMPREPLY[@]} == 1 ]] && ! type -t compopt >/dev/null; then
        COMPREPLY[0]+=' '
    fi
}
if type -t compopt >/dev/null; then
    complete -F _butter_toy butter-toy
else
    # Bash 3 cannot turn off the trailing space for directories per completion.
    complete -o nospace -F _butter_toy butter-toy
fi

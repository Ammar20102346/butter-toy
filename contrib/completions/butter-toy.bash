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
                local file quote=false
                # Bash 3 lacks compopt, so quote paths ourselves in Readline.
                if [[ $- == *i* ]] && ! compopt -o filenames 2>/dev/null; then
                    quote=true
                fi
                while IFS= read -r file; do
                    if [[ $quote == true ]]; then
                        [[ -d $file ]] && file+=/
                        printf -v file '%q' "$file"
                    fi
                    COMPREPLY+=("$prefix$file")
                done < <(compgen -f -- "$cur")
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
}
complete -F _butter_toy butter-toy

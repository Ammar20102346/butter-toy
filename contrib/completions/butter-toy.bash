_butter_toy() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD-1]}
    local command=${COMP_WORDS[1]} choices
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
        case $prev in
            --skin) choices='classic minimal melty' ;;
            --mode) choices='on-demand persistent' ;;
            --state) choices='idle press drag fly rest waking happy jelly whirl menu' ;;
            --out|-o)
                local file
                while IFS= read -r file; do
                    COMPREPLY+=("$file")
                done < <(compgen -f -- "$cur")
                type compopt &>/dev/null && compopt -o filenames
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
    COMPREPLY=( $(compgen -W "$choices" -- "$cur") )
}
complete -F _butter_toy butter-toy

complete -c butter-toy -f
complete -c butter-toy -n __fish_use_subcommand -a 'run toggle summon wake hide rest dismiss quit exit status skin mute unmute toggle-mute mode preview help version'
complete -c butter-toy -n __fish_use_subcommand -s h -l help -d 'Show help'
complete -c butter-toy -n __fish_use_subcommand -s V -l version -d 'Show version'

complete -c butter-toy -n 'test (count (commandline -opc)) -eq 2; and __fish_seen_subcommand_from skin' -a 'classic minimal melty next prev previous'
complete -c butter-toy -n 'test (count (commandline -opc)) -eq 2; and __fish_seen_subcommand_from mute' -a 'on off toggle true false 1 0'
complete -c butter-toy -n 'test (count (commandline -opc)) -eq 2; and __fish_seen_subcommand_from mode' -a 'on-demand persistent'

set -l launch '__fish_seen_subcommand_from run toggle'
complete -c butter-toy -n "$launch" -l mode -x -a 'on-demand persistent'
complete -c butter-toy -n "$launch" -l muted -d 'Start muted'
complete -c butter-toy -n "$launch" -l no-sound -d 'Disable sound'
complete -c butter-toy -n "$launch" -l sound -d 'Enable sound'
complete -c butter-toy -n "$launch" -l volume -x -d 'Effect volume (0 to 1)'
complete -c butter-toy -n "$launch" -l idle-tuck -x -d 'Idle delay in seconds'
complete -c butter-toy -n "$launch" -l output -x -d 'Monitor name'
complete -c butter-toy -n "$launch" -l awake -d 'Start visible'
complete -c butter-toy -n '__fish_seen_subcommand_from run toggle preview' -l skin -x -a 'classic minimal melty'

set -l preview '__fish_seen_subcommand_from preview'
complete -c butter-toy -n "$preview" -l state -x -a 'idle press drag fly rest waking happy jelly whirl menu'
complete -c butter-toy -n "$preview" -l menu -d 'Show context menu'
complete -c butter-toy -n "$preview" -s o -l out -r -F -d 'Write preview PNG'

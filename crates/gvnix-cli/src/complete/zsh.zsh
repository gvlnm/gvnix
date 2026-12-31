#compdef @NAMES@
# completion of gvnix's commands for zsh. In ~/.zshrc, after compinit:
#   source <(gvnix completion zsh)
# or save it as _gvnix in a folder of $fpath.
_gvnix_complete() {
    local gvnix head l
    local -a lines words_ shown
    gvnix=${commands[gvnix]:-'@GVNIX@'}
    # not $LBUFFER: zsh takes an open quote out of it
    local line="${(j: :)words[1,CURRENT-1]} $IPREFIX$QIPREFIX$PREFIX"
    lines=("${(@f)$("$gvnix" __complete zsh "$line" 2>/dev/null)}")
    head=$lines[1]
    shift lines
    for l in $lines; do
        words_+=("${l%%$'\t'*}")
        if [[ -n ${l#*$'\t'} ]]; then
            shown+=("${l%%$'\t'*}  -- ${l#*$'\t'}")
        else
            shown+=("${l%%$'\t'*}")
        fi
    done
    local -a how
    [[ $head == *' open' ]] && how=(-S '')
    (( $#words_ )) && compadd "${how[@]}" -l -d shown -a words_
    case $head in
        :files*) compset -P '--*='; _files ;;
        :dirs*) compset -P '--*='; _files -/ ;;
    esac
}
if [[ $funcstack[1] == _gvnix ]]; then
    _gvnix_complete "$@"
else
    compdef _gvnix_complete @NAMES@
fi

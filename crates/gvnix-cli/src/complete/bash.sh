# completion of gvnix's commands for bash 4 or newer. In ~/.bashrc:
#   source <(gvnix completion bash)
_gvnix_complete() {
    local gvnix out head
    gvnix=$(type -P gvnix) || gvnix='@GVNIX@'
    COMPREPLY=()
    out=$("$gvnix" __complete bash "${COMP_LINE:0:COMP_POINT}" "$COMP_WORDBREAKS" 2>/dev/null) || return
    head=${out%%$'\n'*}
    [[ $out == *$'\n'* ]] && mapfile -t COMPREPLY <<< "${out#*$'\n'}"
    [[ $head == *' open' ]] && compopt -o nospace
    case $head in
        :none*) compopt +o default +o bashdefault ;;
        :dirs*)
            compopt -o filenames
            mapfile -t COMPREPLY < <(compgen -d -- "${COMP_WORDS[COMP_CWORD]}")
            ;;
    esac
}
complete -o bashdefault -o default -F _gvnix_complete @NAMES@

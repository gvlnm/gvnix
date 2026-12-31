# completion of gvnix's commands for fish. In ~/.config/fish/config.fish:
#   gvnix completion fish | source
function __gvnix_complete
    set -l gvnix (command -s gvnix; or echo '@GVNIX@')
    set -l lines ($gvnix __complete fish (commandline -cp | string collect) 2>/dev/null)
    set -l head $lines[1]
    test (count $lines) -gt 1; and printf '%s\n' $lines[2..-1]
    switch "$head"
        case ':files*'
            __fish_complete_path (commandline -ct)
        case ':dirs*'
            __fish_complete_directories (commandline -ct)
    end
end
for name in @NAMES@
    complete -c $name -e
    complete -c $name -f -k -a '(__gvnix_complete)'
end

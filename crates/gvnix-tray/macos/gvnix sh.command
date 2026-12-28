#!/bin/sh
# The icon's "Open a Terminal": `gvnix sh` in the home folder. `gvnix` works in it by its name.
bin=$(cd "$(dirname "$0")/../MacOS" && pwd) || exit
PATH=$bin:$PATH
export PATH
cd
clear
exec "$bin/gvnix" sh

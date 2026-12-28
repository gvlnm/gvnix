gvnix @VERSION@ for Windows (preview)

Unix commands in one program, and a page to use them in your browser.
The page works only on this computer and only reads: it changes and deletes
nothing, and nothing is sent anywhere.


START

1. Unpack the whole .zip into a folder that you keep, for example
   C:\Users\YOU\gvnix. Do not start it from inside the .zip.
2. Double-click gvnix-tray.exe. The page opens in your browser, and a blue
   icon with >_ appears near the clock. Windows may put it behind the arrow ^.
3. Right-click the icon for the menu: open the page, open a terminal, stop,
   start, start when you log in, quit.

Windows may say "Windows protected your PC", because this preview is not
signed. "More info" shows the button "Run anyway". Do that only when the file
comes from https://github.com/gvlnm/gvnix/releases and its checksum is the one
given there. To see the checksum of the .zip:

   certutil -hashfile gvnix-@VERSION@-windows-x86_64.zip SHA256

Where Smart App Control is on, Windows does not start unsigned programs at
all.


IN A TERMINAL

The icon's menu opens one with gvnix's own shell. In another terminal, start
gvnix from its folder.

   gvnix ls -l
   gvnix ps -ef
   gvnix help

"gvnix install-links" makes the commands available under their own names.


REMOVE

Untick "Start when I log in", choose Quit, and delete the folder. gvnix keeps
its snapshots and history in %LOCALAPPDATA%\gvnix, and what you typed in its
shell in .brush_history in your own folder; delete these too if you want
nothing left.


What does not work on Windows yet:
https://github.com/gvlnm/gvnix/blob/main/docs/LIMITATIONS.md
Free software, GPL-3.0-or-later, without any warranty: see LICENSE.txt.
Source code: https://github.com/gvlnm/gvnix

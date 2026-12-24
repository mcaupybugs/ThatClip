#!/bin/bash
# Opens the installed app, searches, and opens the first match. Leaves pictures in smoke/.
set -ex
openbox & sleep 1
thatclip & app=$!
window=$(timeout 60 xdotool search --sync --onlyvisible --name '^ThatClip$' | head -1)
sleep 8
import -window root smoke/1-library.png
xdotool windowactivate --sync "$window"
xdotool type --delay 40 "a colourful fractal"
sleep 8
import -window root smoke/2-search.png
xdotool key Return; sleep 1; xdotool key Return
sleep 6
import -window root smoke/3-video.png
kill -0 $app
kill $app

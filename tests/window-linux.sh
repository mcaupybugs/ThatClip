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
# The bottom line turns this colour when a video can't be played in the window.
trouble=$(convert smoke/3-video.png -crop 1280x60+0+775 +repage -fuzz 4% -fill white -opaque '#ff9d8a' -fill black +opaque white -format '%[fx:mean*w*h]' info:)
echo "problem pixels: $trouble"
kill $app
awk "BEGIN { exit !($trouble < 5) }"

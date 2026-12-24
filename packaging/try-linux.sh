#!/bin/sh
# try-linux.sh <AppImage>: starts it without a graphics card, like the test of the AppImage catalog.
# Fails if it ends or if its window stays empty. Needs xvfb, xauth and imagemagick.
set -eu
xvfb-run -a -s "-screen 0 1280x800x24" sh -eu -c '
    "$1" &
    sleep 15
    kill -0 $! || { echo "It has ended." >&2; exit 1; }
    colours=$(import -window root png:- | identify -format %k -)
    echo "$colours colours on the screen"
    test "$colours" -gt 100
' sh "$1"

#!/bin/sh
count=0
while [ "$count" -lt 4000 ]; do
    echo 'noise noise noise'
    count=$((count + 1))
done
cat > document.log <<'LOG'
noise

! LaTeX Error: Unicode character ⠵ (U+2835)
               not set up for use with LaTeX.

See the LaTeX manual or LaTeX Companion for explanation.
l.58 Prints ⠵

noise
LOG
exit 1

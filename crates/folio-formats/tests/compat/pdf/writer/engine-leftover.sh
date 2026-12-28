#!/bin/sh
fixture_dir=$(dirname "$0")
sleep 600 &
echo $! > "$fixture_dir/descendant.log"
printf '%%PDF-test\n' > document.pdf

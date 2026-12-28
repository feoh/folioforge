#!/bin/sh
fixture_dir=$(dirname "$0")
echo run >> "$fixture_dir/runs.log"
printf '%%PDF-test\n' > document.pdf
echo 'LaTeX Warning: Label(s) may have changed. Rerun to get cross-references right.' > document.log

#!/bin/sh
fixture_dir=$(dirname "$0")
echo run >> "$fixture_dir/runs.log"
: > document.pdf
echo 'No pages of output.' > document.log

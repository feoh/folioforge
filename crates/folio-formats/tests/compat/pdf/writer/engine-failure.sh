#!/bin/sh
fixture_dir=$(dirname "$0")
pwd > "$fixture_dir/cwd.log"
echo engine-failed >&2
exit 3

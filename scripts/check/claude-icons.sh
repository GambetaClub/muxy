#!/bin/bash
. "$(dirname "$0")/lib.sh"
start "${1:-${CHECK_FONT:-}}"
run "python3 -I '$check' draw-icons; exec cat"
capture icons && verdict PASS "$reason" || verdict FAIL "$reason"

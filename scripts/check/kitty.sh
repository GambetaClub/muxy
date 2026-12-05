#!/bin/bash
. "$(dirname "$0")/lib.sh"
start '["JetBrainsMono Nerd Font"]'
run "python3 -I '$check' draw-kitty ${1:-}; exec cat"
capture kitty || verdict FAIL "$reason"
reply=$("$bin/muxy" session read-screen "$session" | grep -o 'kitty-query-reply: .*')
case "$reply" in
  *";OK"*) verdict PASS "$reason, a=q answered ${reply#kitty-query-reply: }" ;;
  *) verdict FAIL "a=q got ${reply:-no reply}" ;;
esac

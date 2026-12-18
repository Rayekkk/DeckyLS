#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# stop_game.sh <appid>: end every process of a Steam game (they all carry SteamAppId=<appid>), so Steam sees it exit.
appid=$1
mapfile -t pids < <(grep -lzx "SteamAppId=$appid" /proc/[0-9]*/environ 2>/dev/null | cut -d/ -f3 | grep -vx "$$")
[ ${#pids[@]} -gt 0 ] && kill "${pids[@]}" 2>/dev/null
for _ in $(seq 1 15); do
  grep -qzx "SteamAppId=$appid" /proc/[0-9]*/environ 2>/dev/null || exit 0
  sleep 1
done
mapfile -t pids < <(grep -lzx "SteamAppId=$appid" /proc/[0-9]*/environ 2>/dev/null | cut -d/ -f3 | grep -vx "$$")
[ ${#pids[@]} -gt 0 ] && kill -9 "${pids[@]}" 2>/dev/null
sleep 2

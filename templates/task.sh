#!/usr/bin/env bash
# Shell task template. Print "progress DONE/TOTAL", then any name=number values to graph.
#   anytop run runs/job1 -- bash task.sh input/*
#   anytop watch -t command runs/job1
set -euo pipefail

process() {
  sleep 1 # Your work on "$1" goes here. Join steps with &&: set -e is off inside "if".
}

total=$#
done=0
failed=0
for item in "$@"; do
  began=$SECONDS
  echo "processing $item"
  if ! process "$item"; then
    failed=$((failed + 1))
    echo "failed: $item"
  fi
  done=$((done + 1))
  echo "progress $done/$total seconds=$((SECONDS - began))"
done

# A nonzero exit is what marks the run as failed.
if ((failed)); then
  echo "$failed of $total items failed"
  exit 1
fi

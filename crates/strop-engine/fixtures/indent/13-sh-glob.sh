#!/bin/sh
for f in src/*.c \
    lib/*.h; do
  echo "$f"
  wc -l "$f"
  cat "$f"
  rm "$f"
done

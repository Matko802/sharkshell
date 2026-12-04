#!/bin/sh
if command -v sharkshelld >/dev/null 2>&1; then
  exec sharkshelld spawn -- "$@"
fi
exec "$@"

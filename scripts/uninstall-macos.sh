#!/bin/bash
# Removes Screen Replay, including files of version 0.1.0 (ScreenRecord), from
# this Mac. Everything goes to the Trash. Clips are kept unless --clips is given.
set -euo pipefail

usage() {
  echo "Usage: $0 [--dry-run] [--clips]"
  echo "  --dry-run  only show what would be removed"
  echo "  --clips    also remove the default clip folders in ~/Movies"
}

dry_run=false
clips=false
for arg in "$@"; do
  case "$arg" in
    --dry-run) dry_run=true ;;
    --clips) clips=true ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

bundle_ids=(com.rkhakov.screen-replay com.screenrecord.app)
binaries=(screen-replay screen-record)
app="/Applications/Screen Replay.app"
lib="$HOME/Library"

candidates=(
  "$app"
  "$lib/Application Support/Screen Replay"
  "$lib/Application Support/ScreenRecord"
  "$lib/LaunchAgents/Screen Replay.plist"
)
for name in "${bundle_ids[@]}" "${binaries[@]}"; do
  candidates+=(
    "$lib/Application Support/$name"
    "$lib/Caches/$name"
    "$lib/HTTPStorages/$name"
    "$lib/Preferences/$name.plist"
    "$lib/Saved Application State/$name.savedState"
    "$lib/WebKit/$name"
  )
done
if $clips; then
  candidates+=("$HOME/Movies/Screen Replay" "$HOME/Movies/ScreenRecord")
fi

found=()
for path in "${candidates[@]}"; do
  if [ -e "$path" ]; then found+=("$path"); fi
done
if [ ${#found[@]} -eq 0 ]; then
  echo "Nothing to remove."
  exit 0
fi

echo "To be moved to the Trash:"
printf '  %s\n' "${found[@]}"
if ! $clips; then echo "Clips in ~/Movies are kept (use --clips to remove them)."; fi
if $dry_run; then exit 0; fi

# Not killed here: that could cut off a recording.
for name in "${binaries[@]}"; do
  if pgrep -x "$name" >/dev/null; then
    echo "Screen Replay is running. Quit it from the menu-bar icon and try again." >&2
    exit 1
  fi
done

read -r -p "Continue? [y/N] " answer
case "$answer" in
  y | Y | yes) ;;
  *) echo "Cancelled."; exit 1 ;;
esac

# Before the app goes: tccutil only knows the identifiers of installed apps.
for id in "${bundle_ids[@]}"; do
  tccutil reset ScreenCapture "$id" >/dev/null 2>&1 || true
done

for path in "${found[@]}"; do
  if command -v trash >/dev/null; then
    trash "$path"
  else # macOS 14 has no trash command
    mv "$path" "$HOME/.Trash/$(basename "$path") $(date +%Y%m%d-%H%M%S)-$RANDOM"
  fi
done
echo "Done. Screen Replay was moved to the Trash."

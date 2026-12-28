#!/bin/bash
# Install the Forklore agent skill in the current project.
set -euo pipefail

main() {
  if ! command -v npx >/dev/null; then
    echo "Forklore's skill installer requires Node.js and npx." >&2
    exit 1
  fi

  # With curl | bash, let the skills CLI read prompts from the terminal.
  if [[ ! -t 0 && -t 1 ]]; then
    exec </dev/tty
  fi
  exec npx skills add 5kyguy/forklore "$@"
}

main "$@"

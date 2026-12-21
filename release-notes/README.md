# Release notes

Run `node scripts/release-notes.mjs` with Node 24 to preview the current package version.
To replace the generated text, commit a nonempty Markdown file such as
`release-notes/v1.2.3.md` with the version bump. Use short headings and bullets
that also read well in a plain-text update dialog.

Without an override, the publisher groups feat, fix and perf commit subjects
since the previous first-parent version tag. Scopes are optional. A ! before
the colon marks a breaking change. Merge subjects and chores are skipped.
The full changelog link remains even when no subjects qualify.

# Project guidelines

- Write Rust code comments, documentation, CLI help, status messages, and errors in English.
- Keep Markdown parsing and the `SpeechSegment` intermediate format independent of provider request and response types.
- Keep provider authentication, request limits, and HTTP details in the provider adapter. Treat script body text as plain text.
- Preserve script order, Unicode titles, and the zero-padding convention. Check output directory emptiness and publish WAV files without overwriting existing entries.
- Read the DeepSeek key from `TTS_API_KEY`. Keep local `.env` values out of version control, logs, and tests. Commit only placeholders in `.env.example`.
- Keep `Cargo.lock` with the CLI and verify changes with `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked`. Use a mock provider for tests that would otherwise send billable requests.

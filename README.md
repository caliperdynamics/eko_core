# eko_core

Shared Rust library for the Eko terminal and iPhone apps. This crate owns the eko/v1 JSONL reader and writer, dates, UUIDv7 creation, tags, active branch resolution, revision history, validation and deletion recovery. It has no UI dependencies.

Place this checkout beside `eko` and `eko_ios`. Both clients currently use Cargo path dependencies. No registry publishing or global configuration is required.

- Use `Day::load` or `Day::parse` to read. Check `issues` before trusting a partial read.
- The terminal uses `store::update` with the configured journal and migration lock.
- File picker clients use `store::coordinated_update` with a validated directory and separate private recovery directory. The client must coordinate file-provider access, check cloud conflicts and handle authorization.
- File locks serialize local access. They cannot prevent disconnected edits on other devices. No distributed merge or automatic conflict resolution is provided.

Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`. Tests use temporary journals.

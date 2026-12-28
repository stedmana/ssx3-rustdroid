# Releasing

The version number is `version` under `[workspace.package]` in the top
[`Cargo.toml`](../Cargo.toml). The app shows it under **About and credits**.

1. Set the new version there, then run `cargo check` so `Cargo.lock` follows.
2. Commit, push to `main`, and wait for CI to pass.
3. Tag that commit: `git tag v<version>` and `git push origin v<version>`.
4. Build from the tagged commit: `scripts/build-apk.sh`. The APK in `dist/`
   is named after the version and signed with the release key in
   `~/.ssx3-rustdroid/`. Every release must use the same key, or people cannot
   update without uninstalling.
5. Publish, with [`recompa.json`](../recompa.json) beside the APK:
   `gh release create v<version> dist/ssx3-rustdroid-<version>-arm64-v8a.apk recompa.json`.
   The [Recompa](https://recompa.app) catalog reads that file from the latest
   release, so every release needs it. After changing it, check it with
   `pipx run check-jsonschema --schemafile https://recompa.app/schema/recompa.json recompa.json`.

Frame generation is in the APK only if `libbloodframe.so` was built first
([`scripts/build-bloodframe.sh`](../scripts/build-bloodframe.sh), Linux or WSL).

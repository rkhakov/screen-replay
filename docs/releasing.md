# Releases

[Back to README](../README.md)

Installers are built only for releases. To publish one, set the same `version` in `app/src-tauri/tauri.conf.json` and `app/src-tauri/Cargo.toml`, commit both together with the updated `Cargo.lock`, then push a matching tag:

```
git tag v0.1.1
git push origin v0.1.1
```

`.github/workflows/release.yml` runs the checks and tests again, builds the Windows installer (`*_x64-setup.exe`) and the universal macOS `.dmg` (Apple Silicon and Intel), and publishes both as a GitHub Release. The workflow stops if the tag does not match the version in `tauri.conf.json` and `app/src-tauri/Cargo.toml`. In the file names spaces become dashes, e.g. `Screen-Replay_0.1.1_x64-setup.exe`.

To try the build without publishing, run the workflow by hand (Actions → Release → Run workflow): it builds both installers and keeps them as workflow artifacts. Re-running a tag's workflow replaces the files of the existing release.

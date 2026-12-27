# YML Value Hints for OpenIDEA

See the **effective Spring Boot configuration value** right in your editor — from the active profile, `.env`, Run Configuration environment variables, or VM options — instead of only the `:default` fallback inside `${...}`.

Built for OpenIDEA plugin API `^1.26` (tested on `0.1.63`). Runs as a sandboxed WebAssembly component with a single capability: `project.read`. It never writes files, never touches the network, and never spawns processes.

[中文说明](./README.zh-CN.md)

## What it shows

- **`application*.yml` / `application*.properties`**: inline `⇒ value [source-file]` hints at the end of `${...}` lines (placed before trailing `#` comments).
- **Real profile-aware resolution**: merges `application.yml` / `bootstrap.yml`, active `application-{profile}.yml` (auto-detected from `spring.profiles.active`, or chosen per project), multi-document `spring.config.activate.on-profile` blocks, `.env` in the project root, and environment variables / `-D` options declared in Run Configurations (`.idea/workspace.xml`).
- **Nested placeholders & relaxed binding**: `${a:${b:default}}`, embedded placeholders inside strings, and relaxed key matching (`security.jwt.secret-key` ↔ `secretKey` ↔ `SECURITY_JWT_SECRET_KEY`).
- **`@Value("${...}")`**: resolved value hint on the annotation's line.
- **`@ConfigurationProperties(prefix = "...")`**: resolved value hint per field (camelCase → kebab-case mapping, Java fields and Kotlin `val`/`var` properties including primary constructor parameters).
- **Hover override chain**: hover a placeholder or configuration property field to see every candidate definition in load order, with the effective winner highlighted.
- **Multi-module friendly**: discovers `application*` files via project file index (`**/application*.yml` etc.), skipping build outputs; profile selection is stored per project root.

## Usage

1. Enable **YML Value Hints** in **Settings → Plugins**.
2. Open `application.yml`, `application.properties`, or a Java/Kotlin class using `@Value` / `@ConfigurationProperties`.
3. Commands available in the Action Search / Command Palette:
   - `YML Value Hints: Switch Active Spring Profile` — pick a profile for the current project without editing files.
   - `YML Value Hints: Refresh Hints` — drop cached snapshots.
4. Settings page: toggle YAML, `@Value`, `@ConfigurationProperties`, and source tags independently, or pin `defaultProfile`.

Using alongside `ruyimg.spring`: if the `= value [default]` hints from `ruyimg.spring` feel redundant, turn off its `showValueInlayHints` setting.

## Known limitations (WASM sandbox)

- **OS environment variables are not directly readable**: the WebAssembly sandbox cannot read the host shell's environment. To model OS-level variables, put them in the Run/Debug Configuration's *Environment variables* (read from `.idea/workspace.xml`) or a `.env` file in the project root.
- **Lightweight source scanning**: `@Value` and `@ConfigurationProperties` are located by fast text scanning rather than a full Java compiler model, so exotic macro/code-generation patterns may not be hinted. Lookups are cached and sized to fit the editor's ~50 ms inlay budget.
- Remote config imports (`spring.config.import` to Nacos / Config Server) are not resolved.

## Building from source

```sh
rustup target add wasm32-wasip2
openidea-plugin build .   # builds dist/plugin.wasm and runs the official package check
cargo test                # resolver unit tests
```

## License

MIT — see [LICENSE](./LICENSE).

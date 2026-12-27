# YML Value Hints (OpenIDEA 插件)

在 Spring Boot 项目里**直接看清最终生效的配置值**，而不是只看 `${key:默认值}` 中的默认值。

适用于 OpenIDEA API `^1.26`（实测版本 `0.1.63`）。纯 WebAssembly 沙箱插件，只申请 `project.read` 一个权限：**只读项目文件，不写文件、不联网、不执行外部程序**。

## 功能

- **`application*.yml` / `application*.properties`**：在 `${...}` 所在行末尾、注释之前显示灰色内联提示 `⇒ 最终值 [来源文件]`。
- **完整覆盖链解析**：按优先级合并主配置（`application.yml` / `bootstrap.yml`）、激活 profile 的 `application-{profile}.yml`、多文档 YAML 中的 `spring.config.activate.on-profile`、项目根目录 `.env`、Run Configuration 环境变量（读取 `.idea/workspace.xml` 中的 `<env>` 与 `-D` 参数）。
- **嵌套占位符与 relaxed binding**：支持 `${a:${b:default}}`、字符串内嵌 `${...}` 拼接、`security.jwt.secret-key` ↔ `security.jwt.secretKey` ↔ `SECURITY_JWT_SECRET_KEY` 宽松匹配。
- **`@Value("${...}")`**：在注解所在行末尾显示解析后的值。
- **`@ConfigurationProperties(prefix = "...")`**：在字段旁显示对应配置键的值（自动做 camelCase → kebab-case 转换，支持 Java 字段与 Kotlin `val/var` 属性/主构造器参数）。
- **悬停查看覆盖链**：鼠标悬停在占位符或属性字段上，弹出 Markdown 详情，列出所有候选定义按优先级从高到低的覆盖链，并高亮当前生效的那一项。
- **多模块与按项目隔离**：优先聚合当前项目内所有 `application*` 配置文件，profile 切换状态按项目根路径分别保存。

## 使用

1. 安装后在 **Settings → Plugins** 确认 **YML Value Hints** 已启用。
2. 打开 `application.yml` 或 `JwtProperties.java` 等文件即可看到 `⇒ ...` 灰色提示。
3. 命令面板（Search Everywhere / Actions）可执行：
   - `YML Value Hints: Switch Active Spring Profile`：交互式选择当前项目的激活 profile（不修改磁盘文件）。
   - `YML Value Hints: Refresh Hints`：清空缓存重新解析。
4. 在插件设置页可以分别开关 YAML、`@Value`、`@ConfigurationProperties` 提示以及 `[来源文件]` 标签，或用 `defaultProfile` 固定 profile。

## 与 `ruyimg.spring` 插件的关系

两者可以共存（提示位置与 `⇒` 前缀不同）。`ruyimg.spring` 的 `showValueInlayHints` 倾向于展示 `${...}` 中的默认值；如果你更关心 profile 覆盖后的真实值，可以在 `ruyimg.spring` 设置中关闭 `showValueInlayHints`，只保留本插件。

## 已知限制（WASM 沙箱）

- **读不到 OS 进程级环境变量**：WASM 插件无法直接读取宿主机 shell 的 `export VAR=...`。如果你的配置值通过系统环境变量注入，请在 IDE 的 Run/Debug Configuration 的 Environment variables 里配置（插件会读取 `.idea/workspace.xml`），或写入项目根目录 `.env` 文件。
- **基于文本行扫描的代码定位**：`@Value` / `@ConfigurationProperties` 通过轻量语法扫描定位，不需要启动 JDT/Gradle 索引，因此极快，但极特殊的复杂代码生成结构可能漏标。所有解析默认在 50ms 预算内完成。
- Spring 的 `spring.config.import`（导入外部 Nacos/Config Server 配置）不在本地解析范围内。

## 从源码构建

需要 Rust 工具链与 `wasm32-wasip2` target：

```sh
rustup target add wasm32-wasip2
openidea-plugin build .            # 编译 dist/plugin.wasm 并做官方 check
cargo test                         # 运行解析器单元测试
```

## License

MIT

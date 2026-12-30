# TableRay Agent 协作约定

## 文档权威与同步

权威顺序：`blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`。
改动产品语义或契约前，先同步上游文档与对应 `docs/adr/`，再改代码；改动技术选型、目录或依赖拓扑前，先同步 `dev-landing.md`。

## 上下文指针（按分支按需读取）

- **产品语义、状态机、数据与服务契约、里程碑验收**：读 [blueprint.md](blueprint.md)。
- **统一领域术语与禁用同义词**：命名代码、文档或接口前读 [GLOSSARY.md](GLOSSARY.md)。
- **品牌、图标资产（`icon/`）、语义色、快捷键、IME、菜单栏与 UI 文案**：读 [DESIGN.md](DESIGN.md)。
- **技术栈版本、目录结构、Crate DAG、脚本入口与 M0–M6 工程方案**：读 [dev-landing.md](dev-landing.md)。
- **不可逆架构决策**：涉及并发复核、待核实门控、UniFFI 事件/批次、薄壳 SwiftPM 架构时读 [docs/adr/](docs/adr/)。
- **修改 Rust 核心引擎、驱动、传输层、SQLite 迁移或 UniFFI**：读 [docs/agents/rust-engine.md](docs/agents/rust-engine.md)。
- **修改 macOS 壳层、SwiftUI/AppKit 视图、`icon/`、菜单栏或 SwiftLint 规则**：读 [docs/agents/macos-app.md](docs/agents/macos-app.md)。
- **编写测试、执行 `M0` 技术尖刺、运行双库故障注入或评审变更**：读 [docs/agents/verification.md](docs/agents/verification.md)。

## 全局硬护栏

- **品牌与身份**：品牌固定写 `TableRay`；一切展示、草稿、比较与提交计划必须绑定完整 `ObjectIdentity`（含 PostgreSQL 可选 `schema`），凭 `config_revision` / `snapshot_revision` 校验一致性。
- **明暗外观与界面一致性**：后续所有新增或修改的界面（窗口、模态弹窗、浮窗/Popover、侧栏、网格、编辑器与 AppKit 自绘视图）必须原生支持「跟随系统 / 浅色 / 深色 / 提高对比度」实时切换，严格遵守 [DESIGN.md](DESIGN.md) §2.2 与 §3.1 的四层表面高程、分级语义透明度、`interactiveAccent` 解耦、WCAG AA 对比度与 AppKit 外观重绘红线，严禁只按浅色外观设计。
- **数据保真与写入安全**：写入语句与并发复核只基于原始 `TypedValue`，绝不由格式化显示文本反推；图形修改先本地暂存再经带环境名的显式提交，`⌘S` 仅保存本地文件或草稿；未知提交进入持久化 `VerificationItem`，绝不自动重放。
- **测试数据隔离**：所有开发、测试与基准仅使用 `fixtures/` 合成数据及本机 Docker 临时容器（`mysql:8.4.4` / `postgres:17.2`），严禁访问个人数据库、读取个人 Keychain，也严禁将真实凭据、真实截图或 `.gitignore` 中的 `TableRay-Light-Dark/` 原包纳入代码或提交。
- **诚实交付**：每次聚焦单张开发卡或单个技术尖刺；交付前运行 `./scripts/check.sh`（涉及数据库时加跑 `./scripts/test-dbs.sh`），缺失实机/容器环境如实标为「未验证」，绝不伪造输出、跳过门禁或删除失败样本。
- **工作结束闭环**：每轮完成后在当前阶段计划文档（`plan-*.md`）更新完成状态、实测证据与阻断项；未经用户明确指令，不自行推送远端或执行发布动作。

## Agent skills

### Issue tracker

Local markdown files under `.scratch/<feature>/`. See `docs/agents/issue-tracker.md`.

### Triage labels

Default canonical triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context (`GLOSSARY.md` and `docs/adr/` at the repo root). See `docs/agents/domain.md`.

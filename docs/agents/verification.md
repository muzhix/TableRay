# 测试、尖刺验证与评审指南

编写测试、执行 `M0–M4` 技术尖刺、运行双库集成/故障注入或评审开发卡时遵守本指南。

## 验收门禁与脚本

- **本地与 CI 统一门禁**：提交前运行 `./scripts/check.sh`（覆盖格式、`clippy -D warnings`、`cargo-deny`、Crate DAG 边界、UniFFI 绑定零漂移、Rust 单测、`swiftformat`、`swiftlint` 与 `swift test`）。
- **双引擎真实集成**：修改驱动、事务、并发编辑、结构比较或导入导出时，运行 `./scripts/test-dbs.sh`（对接固定 Docker `mysql:8.4.4` 与 `postgres:17.2` 容器及 `fixtures/` 合成数据，测试按运行标记隔离清理）。
- **CI 双轨分工**：`engine-linux`（`ubuntu-latest` + 原生双库 `services:`）承担全部 Rust 检查、双库集成与 TCP 故障注入；`macos-app`（`macos-15`）先跑 `gen-bindings.sh` 组装 gitignore 的 `TableRayCoreFFI.xcframework`，再承担绑定校验、SwiftLint、`swift test` 与 `build-macos.sh`。
- **Release DMG**：推送 `x.x.x` / `vx.x.x` tag，或在 GitHub Actions 手动发起 `.github/workflows/release.yml` 并指定已存在的同格式 tag；流水线先 `./scripts/gen-bindings.sh` 组装 XCFramework，再运行 `./scripts/check.sh` 与 `./scripts/package-dmg.sh`，发布可供下载的 `TableRay-<版本>-macOS.dmg`。

## 故障注入与技术尖刺纪律

- **真实 TCP 协议帧故障注入**：未知提交与断线恢复测试必须通过 `tableray-acceptance` 内嵌的本地 TCP 代理（`127.0.0.1:0` → Docker MySQL/PG）在 `COMMIT` 转发前与回包前注入真实 `TCP RST`，严禁往生产驱动中塞入 `#[cfg(test)]` 模拟钩子。
- **Just-In-Time 尖刺准入**：
  - 进 M1 前必过：`S1`（图标方案）、`S2`（UniFFI 宽表批次）、`S3a`（MySQL 8.4）、`S3b`（PostgreSQL 17）、`S4`（`NSTableView` 200 列滚动）；
  - 进 M2 前必过：`S6`（TextKit 2 + IME + Tree-sitter）；
  - 进 M4 前必过：`S5`（OpenSSH + `SSH_ASKPASS` + 进程组回收）。
- 每项尖刺完成后必须将实测数据与选型结论沉淀为 `docs/adr/000N-*.md`，再推进下游开发。

## 三维验收证据与评审排查顺序

每个用户功能交付三类证据（记录于 `docs/acceptance/Txx.md`）：**专业能力正确性**（合成样本与双库实测）、**原生交互可复现**（固定窗口尺寸 `1440×900 / 1280×800 / 1024×700`、明暗/高对比度截图、键盘路径与焦点恢复）、**Rust 核心独立验证**（脱离 UI 跑通并发、取消与性能分段采样）。

代码评审按以下优先级排查阻断缺陷：
1. **数据误写或覆盖**：越界粘贴、并发冲突未拦截、已删行静默成功、跨环境目标漂移。
2. **精度或编码损失**：大整数/`DECIMAL`/`NUMERIC` 失真、时区误换算、二进制/坏编码被文本改写。
3. **凭据或敏感信息泄露**：日志、诊断包、无密码导出清单、菜单栏文本、SSH 参数或磁盘临时文件泄露。
4. **主线程卡顿或资源失控**：主线程阻塞 I/O、逐格跨 FFI、无界队列、导出未走原子临时文件。
5. **状态机欺骗**：取消请求显示为已终止、断线未知提交被自动重放、截断结果标为全量、无权限混同对象缺失。

## 验收记录精简模板（`docs/acceptance/Txx.md`）

```markdown
# Dxx / Txx 任务名（目标阶段）

- 关联蓝图与 ADR：蓝图 §x.y / ADR-000x
- 专业能力证据：合成样本、双库验证命令、边界/负例结果
- 原生交互证据：键盘路径、焦点去向、宽窄窗与明暗截图路径
- Rust 核心证据：无界面验收命令、并发/取消/断线注入、耗时与内存分段
- 结论：通过 / 部分通过 / 未通过 / 未验证（附阻断项与下一任务）
```

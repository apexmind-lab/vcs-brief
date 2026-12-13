---
name: vcs-brief
description: When orienting a git working tree or inspecting a GitHub pull request, review comments, and failing CI logs.
description@opencode: 需要一次性查看 git 工作区定向或聚合 GitHub PR 状态、行内评审意见与失败 CI 日志时使用。
---
<!-- variant:opencode -->
# vcs-brief

单次调用完成只读的本地 git 工作区定向，或聚合 GitHub PR 状态、未解决行内评审意见与失败 CI 日志尾，全部参数、JSON 字段与预算细节见 `vcs-brief --help` 及 `vcs-brief <subcommand> --help`。

## 成功路径

1. **查看本地工作区定向**：运行 `vcs-brief git`；退出码 `0` 直接读取摘要，退出码 `1` 说明当前不在 git 仓库或 git 执行失败，退出码 `2` 检查参数（见 `vcs-brief git --help`）。
2. **查看 GitHub PR / Review / CI**：运行 `vcs-brief pr`（当前分支）或 `vcs-brief pr <num|url>`；退出码 `0` 直接读取摘要（输出中含 `warning:` 时代表个别过期/外部日志已降级但不阻塞其余内容），退出码 `3` 表示目标 PR 不存在，退出码 `1` 跑 `vcs-brief doctor` 核查 `gh` 登录与网络，退出码 `2` 检查 PR 参数或 URL（见 `vcs-brief pr --help`）。
3. **核查运行依赖**：运行 `vcs-brief doctor`；退出码 `0` 表示 `git` 与 `gh` 可用（`WARN:` 表示 `gh` 未登录但本地 `vcs-brief git` 可正常使用），退出码 `1` 补齐缺失的 `git` 或 `gh`（见 `vcs-brief doctor --help`）。
<!-- /variant -->
<!-- variant:claude,antigravity,muse,grok,cursor,agents,codex -->
# vcs-brief

Run one read-only command for local git working-tree orientation or budgeted GitHub PR, review-thread, and failing CI log aggregation. Read `vcs-brief --help` and `vcs-brief <subcommand> --help` for the full Tool Manual, flags, JSON fields, and exit codes.

## Success Path

1. **Orient a git working tree**: Run `vcs-brief git`; exit `0` returns the bounded brief, exit `1` means not in a git repo or git failed, and exit `2` means invalid flags (see `vcs-brief git --help`).
2. **Inspect a GitHub PR, reviews, and failing CI**: Run `vcs-brief pr` (current branch) or `vcs-brief pr <num|url>`; exit `0` returns the bounded brief (any `warning:` line marks per-check log degradation without failing the rest), exit `3` means target PR not found, exit `1` means `gh` auth/network/API failed (run `vcs-brief doctor`), and exit `2` means invalid arguments or URL (see `vcs-brief pr --help`).
3. **Check environment dependencies**: Run `vcs-brief doctor`; exit `0` confirms `git` and `gh` exist (`WARN:` on `gh auth status` leaves offline `vcs-brief git` usable), and exit `1` indicates missing `git` or `gh` (see `vcs-brief doctor --help`).
<!-- /variant -->

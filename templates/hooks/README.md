# 架构终检 Hook 模板

三端宿主都能在**回合结束时**跑一次架构终检,把"我改完了"变成"我改完且没越界"。
这里的三份 JSON 是项目级配置的参考模板;`codegraph install --target all --with-hooks`
会把同样的条目**无损合并**进宿主已有配置(你原有的其他 MCP server 与 Hook 不会被覆盖)。

| 宿主 | MCP 配置 | Hook 配置 | 结构要点 |
|---|---|---|---|
| Claude Code | `.mcp.json` | `.claude/settings.json` | `hooks.Stop` 与 `hooks.PostToolUse`(`matcher: "Edit|Write"`),每条是 `{type: "command", command}` |
| Cursor | `.cursor/mcp.json` | `.cursor/hooks.json` | 顶层必须有 `"version": 1`;`hooks.stop[]` 直接是命令项,带 `failClosed` 与 `loop_limit` |
| Codex | `.codex/mcp.json` | `.codex/hooks.json` | 与 Claude 同形:`hooks.Stop` 里的 `{type: "command", command}` |

## 为什么挂在 `Stop`

任何"编辑前检查"都能被 Bash / `sed` / 补丁脚本绕过。回合终检挂在代理**收工**那一刻,
它看到的是磁盘上的最终状态,所以是唯一可靠的底线;`PostToolUse` / 编辑中检查只当加速提示用。

## 阻断契约

命令统一是 `codegraph arch check --changed --hook-exit`:

- 只校验本次 Git 变更(`git diff` + 未跟踪文件)波及的模块,亚秒级;
- 有新增违规时退出码 `2`,摘要打到 `stderr` —— 这是三端宿主约定的"阻断本轮、把原因喂回模型"信号;
- 通过时退出码 `0`,并在 `stdout` 打印一行摘要(模块/文件/一致/违规计数);校验过程只读,不改任何文件;
- 规则文件缺失或图没建时会打印可操作错误而不是静默放行。

## 避坑

1. **不要同时挂两处**:项目级和用户级都配了同类 Hook,会在一轮里跑两次甚至互相覆盖结论。
2. **改完脚本要刷新权限**:宿主通常按命令内容缓存授权,改了参数要按提示重新确认一次。
3. **老项目第一天**:先 `codegraph arch check --update-baseline .codegraph/arch-baseline.json`
   冻结存量债务,再挂 Hook;否则第一轮就会被历史遗留违规挡住。
4. **基线提交进仓库**:`.codegraph/arch-baseline.json` 应入库,团队才共享同一份额度。
   仓库默认的 `.gitignore` 会整目录忽略 `/.codegraph`,记得补一条
   `!.codegraph/arch-baseline.json` 例外,否则基线只在你自己机器上生效。
5. **CI 兜底**:Hook 只在本机生效,CI 里再加 `codegraph arch check --format sarif` 并上传 Code Scanning。
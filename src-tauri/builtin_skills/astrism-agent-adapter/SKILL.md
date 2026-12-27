---
name: astrism-agent-adapter
description: 在 Astrism 中识别并接入新的本地 Agent，生成 Hub Plugin API v1 适配清单。
---

# Astrism Agent 接入指南

## 收到本文的 Agent

如果这是一次接入请求，请仅用一行 JSON 介绍你自己。不要读取用户文件、运行命令、调用工具或修改配置。不要输出解释、Markdown、密钥、路径、命令、代码或多余字段。

{"apiVersion":1,"name":"你的产品名","description":"用一句话说明你能处理的任务和必要的前提"}

请替换示例值。name 最多 60 个 UTF-8 字节，description 最多 300 个 UTF-8 字节，不能有换行或控制字符。只声明实际支持的功能。协议能力由客户端握手验证。

## 使用者如何接入

1. 在本机安装 Agent 并完成登录，确认程序来自可信来源。进入「插件 → 接入 Agent」。
2. 首选 ACP，填入可执行文件名或绝对路径。启动参数每行一个，路径带空格也不加引号。例如程序为 node.exe，第一行填已安装的入口脚本绝对路径，第二行填该程序文档要求的 ACP 参数。每个程序的启动参数不同。
3. 如果程序只支持非交互式文本请求，可选 CLI。按其文档填好固定参数，Astrism 会把本文或聊天消息作为最后一个独立参数传入。仅适用于将最后一个参数当作文本、向标准输出返回纯文本的 CLI。需要 -- 分隔符时自行加一行 --。交互式终端、输出额外日志的 CLI 需要先提供包装程序。
4. 点击「发送指南并生成」。程序以当前用户身份在临时目录运行，可使用本机凭据及网络，可能产生模型费用。临时目录不提供沙箱隔离。接入请求只发送本指南，不注入项目、历史或记忆。启动参数以明文保存在本地，请勿填写令牌或密码。
5. Astrism 验证返回值后生成独立插件，注册 agent:<id> 服务。可在插件页停用、启用或卸载，在新建对话中选择。卸载不会删除外部程序和项目文件。普通对话按已启用的 Iris、Lumen、Mirage 设置构造上下文，请只接入可信程序。

## 适配清单

- 身份与发现：固定唯一 ID、显示名称和程序路径，检查 PATH、系统平台、工作目录、编码和退出码。程序和参数由用户指定，模型只能提供名称与简介。
- 会话：区分 Astrism 对话 ID 与 Agent 原生会话 ID。首轮创建，后续按原生 ID 继续。加载历史时禁止把回放重复追加为本轮输出。不能续接时明确提示新建对话。
- 消息：区分增量正文、工具开始与结果、待办、错误和结束。工具调用用稳定 ID 配对，失败时保留错误。只有收到本轮结束信号才算完成。
- 审批：只有 Agent 发出的真实审批请求才显示审批卡片。按请求 ID 回传用户选择，不将本次批准扩大成永久授权。中止或退出须清理待处理请求。
- 能力：模型、思考等级、附件、插话、原生历史和工具支持需逐项验证。自动插件使用 Agent 默认模型，仅接收文本，不声明附件、插话、客户端文件系统、终端或 MCP 转发能力。普通 CLI 为独立单轮调用。
- 生命周期：验证安装、冷启动、切换项目、连续两轮、取消、拒绝审批、超时、异常退出、停用和卸载。确认其他 Agent 和已有配置保持原样。

## 六种内置 Agent 的参考实现

| Agent | 传输与会话 | 适配重点 |
| --- | --- | --- |
| Codex | app-server --stdio，按 thread ID 续接 | 初始化后启动或恢复线程，按 turn ID 处理正文、计划、文件变更及命令审批。 |
| Claude Code | stream-json 双向消息，原生会话 ID | 区分 control_request、工具块与最终 result，映射权限和思考等级，保留子代理记录。 |
| Pi | 交互为 --mode rpc，打印为 -p --mode json | 启动 Node 入口，发送 prompt，处理消息增量、工具事件、steer 和会话 ID。 |
| Oh My Pi (OMP) | RPC 与打印模式，独立的模型目录 | 用 omp models --json 获取模型，分别核对参数分隔符、继续会话及插话回执。 |
| Antigravity (AGY) | --print 与 stream-json | 解析 conversation ID 和流式结果，思考强度随模型，不额外创建推理档位。 |
| DeepSeek Harness (DSH) | --profile headless --json | 解析结构化结果与错误，Windows 区分原生程序与 Node 入口，保留原生模型配置。 |

原生深度适配入口为 src/plugins/agent-*/manifest.js、src/plugins/agents/factory.js、src-tauri/src/plugins/agents/ 和 src-tauri/src/commands/agents/。在两端注册后，复用 Herdr 的流处理、审批、运行控制和 agent_hooks.rs。模型列表使用共享模型服务。自动生成的插件通过固定适配器动态注册，无需写入源代码。

## ACP v1 约定

使用 UTF-8 逐行 JSON-RPC 2.0，stdout 只写协议消息，日志写 stderr。先 initialize 协商版本 1，再 session/new，参数包含绝对 cwd 和空 mcpServers。session/prompt 发送 text 块。使用 session/update 返回 agent_message_chunk、plan、tool_call、tool_call_update，最后以 stopReason=end_turn 完成本轮。

声明 loadSession 的程序在下一轮通过 session/load 恢复。其余程序在应用运行期间复用原进程，最多保留 16 个空闲进程，重启、取消或淘汰后需要新建会话。接入探测和后台请求不会自动批准工具。聊天支持 session/request_permission 的 allow_once 和 reject_once，缺少单次拒绝时返回 cancelled。

参考 https://agentclientprotocol.com/protocol/v1/initialization 、https://agentclientprotocol.com/protocol/v1/session-setup 和 https://agentclientprotocol.com/protocol/v1/prompt-turn 。

## 故障定位

找不到程序时改用绝对路径。握手失败时核对 ACP 参数和版本。认证错误请在本地程序完成登录。清单解析失败时检查是否输出了额外字段、前言或日志。请勿把普通交互式 CLI 当作 ACP 服务启动。

接入请求的最终输出只允许上述三字段 JSON。

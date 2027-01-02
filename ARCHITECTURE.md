# Astrism 架构与设计约定

本文是维护者和参与开发的 Agent 共用的架构参考。它解释组件为什么存在、各自拥有哪部分状态、请求如何流转，以及修改功能时优先复用哪里。面向使用者的操作说明见 [产品指南](src-tauri/builtin_docs/astrism-guide.md)；实现细节以当前源码为准。

本文描述当前维护分支的架构。文中“设计”表示预期行为，“实现差距”表示尚未完成的改进，不应把预期描述成已交付功能。

## 1. 产品层级和职责

Astrism 是本地优先的开发工作区，不是一个按聊天记录归类的 IM 客户端。项目是长期协作边界；会话可以临时存在，也可以归属项目，工作树为具体执行提供独立目录。

```mermaid
flowchart TD
    U[用户] --> S[Stella 全局搭档]
    U --> P[Project Hub / 项目]
    S --> P
    P --> W[项目工作树]
    W --> A[Aureole]
    W --> E[外部 Agent]
    P --> G[Group Chat / Galaxia]
    G --> A
    G --> E
    A --> L[Lumen]
    E --> L
    A --> M[Mirage]
    S --> M
    A --> I[IRIS]
    P --> I
    A --> N[模型网关]
    S --> N
```

| 组件 | 核心职责 | 不应承担 |
|---|---|---|
| Stella | 用户层面的常驻个人搭档；了解项目、会话和 Agent，按需查证、协调任务 | 被固定绑定到某个项目；每轮遍历所有项目；替代工程执行 Agent |
| Project Hub / Worktree | 管理项目、会话、源码、Git 和执行目录 | 将任意会话当作同一项目；用群聊或 IM 分组代替项目归属 |
| Aureole | 独立原生执行 Agent，直接调用 Astrism 工具，维护自己的会话及模型工具循环 | 转发给另一个 Agent 才能完成自身原生工具调用；复制一套 Lumen、IRIS 或网关 |
| 外部 Agent 适配器 | 连接实际 CLI、会话、模型与协议；映射真实事件 | 修改主程序来硬编码某个厂商的交互选项 |
| Galaxia / Dispersion | 任务分解、委派、并行执行和交接 | 等同于群聊，或让多个 Agent 为同一简单问题反复消耗额度 |
| Group Chat | 围绕项目的共享讨论空间，所有成员仍有自己的会话 | 自动同步全部上下文给所有成员或自动创建无关任务 |
| Lumen | 项目、会话两级摘要与用户需求备忘录；Aureole 用于压缩接续，外部 Agent 按需读写 | 长期偏好记忆、独立重复任务数据库、靠关键词猜测任务是否完成 |
| Mirage | 跨会话长期记忆、选择性检索、后台整理和来源追溯 | 每轮重建系统提示词、替代当前任务状态、将失败过程自动提升为可靠经验 |
| IRIS | 可理解的项目功能地图和对话内可视化、交互 Artifact | 只有文件依赖关系的图；为了展示而额外发起重复推理 |
| Spark | 输入预测；Efficient 用指定廉价模型，Boost 复用已有会话上下文 | 另造上下文管理器或默认用昂贵主模型跑 Efficient |
| 模型网关、Trace、用量 | 配置真实路由；观察请求、响应、缓存和使用量 | 猜测模型私有上下文或伪造计费信息 |

Stella 可以在当前聊天中访问一个或多个明确相关的项目（例如用户附带 IRIS 功能资料），这不改变它在全局层级的位置。父子 Agent 的模型上下文本来就是隔离的，协作应交接必要的目标、工作状态和结果，而非复制整份历史或建立额外的 ID 关联机制来代替上下文。

## 2. 执行与插件边界

- GUI 用户操作 → Tauri 入口 → 现成的 Rust 服务或 Agent 运行时 → 流式事件 → 对话/工作台。Aureole 的桌面请求由同目录 `aureole.exe` 执行模型请求与工具循环，桌面负责界面和必要回调；TUI 复用核心执行能力，不依赖桌面渲染器。
- 外部 Agent 使用实际支持的协议。Herdr 提供适用终端会话的保活，ACP 提供结构化交互；官方 Codex/Kimi 等协议及其特有行为由各自适配器维护（Kimi 交互使用 ACP，协作使用 KAP）。不假设每种 CLI 的协议和能力都相同。
- 核心提供共享的模型目录/选择器、思考强度滑条、终端、会话事件、工具接口和插件生命周期。厂商特有模型名、档位、命令、设置项及能力声明属于相应插件。市场按需安装外部适配器，安装插件不等于安装或登录其 CLI。Rust 保留编译期模块，不为了插件边界拆成另一套进程或动态 Rust ABI。
- 原生工具优先复用已有 handler：Aureole 直接调用；外部 Agent 可经 MCP Bridge 或其原生扩展接入相同服务。普通 Aureole 的可用工具名称与参数结构已在请求中声明；`load_tools` 只补充精简过的字段说明，不是第二次申请能力。未启用的插件和确实不存在的运行环境不应声称具备工具。
- 用户明确选择的执行模式和实际工具能力是边界。工具用不用、何时搜索、何时画图、如何完成复杂任务由模型根据意图决定；不要再叠加关键词分桶、字面词匹配、一次只申请一个工具等推测性机制。

主要入口：[Aureole 执行循环](src-tauri/src/commands/aureole_agent.rs)、[桌面 worker](src-tauri/src/commands/aureole_agent/worker.rs)、[TUI](src-tauri/src/commands/aureole_agent/tui.rs)、[工具公共实现](src-tauri/src/native_plugin_tools.rs)、[MCP Bridge](src-tauri/src/mcp_bridge.rs)、[Agent 适配器](packages/adapter-runtime/)、[市场包](packages/)、[前端插件宿主](src/scripts/plugins/host.js)、[插件 SDK](sdk/)。

### 2.1 插件 API 是扩展契约，不是开关

**插件的判定标准：新增或改变某个插件的具体行为，应主要修改插件自己的代码及声明，而不是为这个插件往宿主的通用流程里增加专用分支。** 关闭或卸载后，其贡献的功能消失，宿主和其他插件照常运行，用户配置仍可保留。

V2 支持独立 JavaScript 代码包：插件市场可以导入本地 JSON 或从网址下载清单并安装，磁盘注册表管理启停与版本，WebView 通过插件协议加载包内 ES 模块和 CSS，不需要改主程序。开发接口见 [Hub Plugin SDK](sdk/hub-plugin.d.ts) 与 [插件文档](sdk/README.md)。原生 Rust 能力仍随应用编译；各厂商适配器目前仍包括可下载声明与编译期协议桥接。宿主不应因新增功能而增加厂商特有逻辑。

演进现有 SDK 与宿主时，先补足实际缺失的扩展点，而不是建立第二套插件系统：

| 宿主提供通用 API | 插件自行实现并注册 |
|---|---|
| Agent 注册、会话创建/恢复/发送/停止、标准事件、能力声明 | Codex/Kimi 等真实协议、模型列表、厂商参数映射、会话恢复策略 |
| 共享设置、模型选择、强度选择和 UI 插槽 | Kimi 的三个实际档位、Codex 的专有选项、相应视觉样式和设置字段 |
| 工具贡献和调用、项目/会话上下文、已有事件及服务 | 插件自己的工具定义、执行函数、数据读取与展示 |
| 模型请求/响应扩展点（可声明顺序及适用路由） | Polarizer 的脱敏和还原算法；可选网关提供方的实际路由实现 |
| activate/dispose、服务及事件注册注销、版本化设置与存储 | 插件的初始化、后台逻辑、资源清理、专有配置迁移 |

上表是目标接口范围，不是已经实现的 API 清单。接口只需覆盖现有的真实需求；不要一开始设计巨大的通用协议。现有 Rust 仍编译成应用程序，可以保留集中注册表，但宿主经接口分发，实际行为留在插件模块，不需要把原生 Rust 拆成动态库或独立进程。确实需要市场独立下载并执行新的插件代码时，需要明确包入口、兼容 API 版本和真实加载方式；单纯下载一个 JSON 开关无法实现这一点。

例：给 Kimi 增加模型或修改强度档位，应在 Kimi 插件修改能力或 UI contribution，通用选择器只消费这些声明；给 Polarizer 增加一类脱敏方式，应在 Polarizer 实现，宿主只运行已注册的请求处理扩展。若实现必须在多个公共页面、网关和调度器反复加 `if agent == "kimi"` 或 `if plugin == "polarizer"`，先完善对应扩展点。允许宿主为所有插件新增一个真正缺失的共用 API，并迁移现有实现；不允许把每个插件专属功能包装成一个专用 API 继续堆到宿主。

实际验收：以一个插件新增或调整一项能力为例，确认其自身代码/包声明能够实现变更、通用 host 不需要具体插件逻辑，启停时服务和界面正确注册/注销，其他 Agent 不受影响。不要用“市场里出现卡片”“开关能切换”替代功能验收。

**禁止硬编码动态能力与斜杠命令**：模型列表、思考强度档位、斜杠命令、MCP 服务与权限状态必须来自协议实时上报、本机配置/目录实时扫描或协议层真实实现导出的单一事实源，**严禁**在插件 `discovery.rs` 或主程序里手写静态 `builtin` 斜杠命令列表凑数（否则补全出的命令若未被协议处理，会被当作普通文本发给模型造成误导）。ACP 代理的内置命令统一由 `available_commands_update` 动态捕获，Claude 由 `system/init.slash_commands` 动态捕获，Codex 等无命令枚举 RPC 的协议必须由 `protocol.rs` 真实处理分支导出单一事实源。

## 3. 上下文：固定、可变、可丢弃

以下描述普通 Aureole 会话；外部 Agent 的内部上下文由各自运行时管理，Astrism 只能控制自己的注入和可观察事件。Hypernova 同样复用 Aureole 的上下文编排，只增加其模式提示和唤醒工具。

| 部分 | 内容与生命周期 |
|---|---|
| 固定 | Agent 系统提示、项目约定与技能索引、已启用工具结构、会话初始 Mirage 索引。尽可能保持序列化前缀稳定；真正发生更新时追加差异或在必要边界重建。 |
| 可变 | Aureole 的 Lumen 摘要与需求快照、当前目标及用户最新补充。会话初始载入项目摘要，压缩时更新会话摘要；不每轮重写。项目级由 Mirage Dream 增量汇总。外部 Agent 不自动注入 Lumen。 |
| 可丢弃 | 已处理的早期对话、冗长工具结果及不必带入后续推理的细节；从请求窗口压缩移出不等于删除真实会话记录。必要时重新读取原文。 |

正常新轮次沿用已有前缀和可复用的模型历史，追加本轮输入，再按能力执行工具。工具结果接在对应调用后面，而不是把整份工具输出重新塞回系统提示词。实际使用量和上下文窗口来自当前模型及 Trace；无法得到的数值不伪造。进程重启时可以用落盘记录恢复，但恢复后的请求不保证与内存中的原始模型历史完全相同，亦不保证缓存命中。

当前普通原生会话的自动压缩阈值预设为上下文窗口的 60%，可配置。压缩时由正在工作的 Agent 写出下一段上下文，尽量保留用户意图与真实结果；随后移出旧内容，而不是每句话调用一个额外的摘要模型。不另外启动 Lumen 合成任务；项目汇总由 Mirage Dream 使用既有配置完成。对应实现：[context.rs](src-tauri/src/commands/aureole_agent/context.rs)、[prefix.rs](src-tauri/src/commands/aureole_agent/context/prefix.rs)、[compaction.rs](src-tauri/src/commands/aureole_agent/context/compaction.rs)、[agent_hooks.rs](src-tauri/src/agent_hooks.rs)。

### Aureole Goal / Plan 和 Hypernova

Aureole 的 `/goal`、`/plan`、计划提议和确认是独立 Agent 会话状态，由 [aureole_state.rs](src-tauri/src/commands/aureole_state.rs) 管理；`update_plan` 是实际执行 Agent 的进度清单。这些不是项目需求或轨迹。Lumen 不从聊天消息猜测另一个目标，也不把计划的历史工具结果再复制成任务清单。

Hypernova 是同一 Aureole 执行循环的持续模式。用户输入成为 Goal，使用现有 Plan、grill-me、request_user_input 完成对齐。用户审核后调用同一 Aureole worker，主 Agent 根据真实任务和配置的档位模型自行选择直接执行、Galaxia 分光或普通项目群聊。普通群聊创建、查看和发言复用现有群聊服务；Galaxia 的独立代理任务使用既有派发接口和可选模型参数。Hypernova 只保存本次批准方案的唤醒快照、路由选择与持久化领取状态，不再按固定批次拆步骤或写第二份执行进度。Agent 可在执行中预约下一次唤醒；执行期间不开放 IRIS，结束后可按需生成报告。既有实际取消、用户插话和会话恢复路径仍共用。

源码：[Aureole](src-tauri/src/commands/aureole_agent.rs)、[Hypernova 模式](src-tauri/src/commands/hypernova/runtime.rs)、[唤醒](src-tauri/src/commands/hypernova/wake.rs)、[群聊原生工具](src-tauri/src/commands/stella/group_chat_tools.rs)。

### Lumen：两级备忘录

- **项目级**记录跨会话的整体项目现状、功能与实现方式、架构、重要约定和用户需求。Mirage Dream 使用同一套选定的模型配置增量整合尚未汇总的会话记录；必要时补齐未形成会话摘要的新历史。没有变化就不调用模型，成功写入才推进同步位置。
- **会话级**记录当前会话的接续摘要和用户实际提出的需求。Aureole 压缩时由正在工作的 Agent 主动写入，不独立调用摘要模型。外部 Agent 自己管理上下文，不自动注入 Lumen；可通过工具主动读取、写入备忘录，在任务会话结束前提醒维护，而不是强制另起一次推理。
- **需求**合并原任务和轨迹的语义：用户实际提出的事项、实际进展和验收状态。Agent 根据证据更新状态，而非程序从命令、SHA、分支、关键词或提交次数猜测。内部 Todo、Goal、Plan 仍归各 Agent。无需专门跨会话匹配需求。
- 实际文件改动归属由 Trail 记录，Lumen 展示其证据而不复制事件账本。Git、IRIS 等实时事实各自由对应组件提供。原始会话历史不改写。

源码：[Lumen](packages/lumen/backend/main.rs)、[Aureole 上下文](src-tauri/src/commands/aureole_agent/context.rs)、[Mirage Dream](packages/mirage/backend/dream.rs)。

### Mirage：记忆与工作状态不同

普通 Aureole 初始记忆索引冻结在当前会话内；需要更具体或最新的长期信息时使用 `mirage_search`，检索结果作为当前工具结果追加，不偷偷更换稳定前缀。Stella 也以索引和按需查询为主。不同外部协议的历史访问和注入能力有差异，不应宣称它们与 Aureole 完全相同。

后台整理读新增真实来源并提炼长期知识，不用重复检索或让所有历史常驻。用户明确修正的内容、可靠经验及可追溯来源才值得保留。未来学习新工具或策略属于 Mirage-Next 的探索方向，必须观察后续任务结果来判断改进是否有效；不是多存一份 Skill 就代表能力提升。现有 Mirage 实现与未来实验分开演进。

源码：[Mirage 插件入口](packages/mirage/backend/main.rs)、[Dream 整理](packages/mirage/backend/dream.rs)、[原生会话读取与前缀冻结](src-tauri/src/commands/aureole_agent/context.rs)。

## 4. IRIS、Spark 与网关

- **IRIS 项目地图**应能回答“有哪些功能、各有什么用、如何实现”，能追溯真实文件/符号并与 Lumen、Stella、项目会话衔接；文件关系图是辅助而非最终目的。
- **IRIS 对话可视化**：当图表、对比、流程或交互展示比纯文字更清楚，Agent 主动调用 `iris_render` 或使用现成支持的结构输出，不要求用户使用特定关键词。普通 Aureole 在当前基线已经直接提供已启用的 renderer schema。IRIS 复用已有结构化数据和渲染器；复杂 Boost 生成若需要推理应明确使用已有上下文，不能把每段回复都自动转成一次新请求。目前手动 Enhance 仍是基于选定回复的额外推理，这并不是自动无成本展示。
- **Spark** 的 Efficient 使用用户选定的低成本模型；未配置时不悄悄改用主模型。Boost 尽量复用真实会话模型输入及最终回复；无完整上下文 API 的 Agent 按实际能力回落。预测开销不能简单按 Token 数量推断，缓存、模型价格和额外请求都影响费用。
- **模型网关**默认原生可独立工作。启用 Magpie 时由其接管模型目录与路由，关闭后恢复保留的原生配置。Polarizer 是可选请求层插件，通过运行时服务处理原生直连模型的消息、工具说明与返回内容。外部 CLI/ACP 只处理 Astrism 送出的文本（含系统提示与上下文）及最终回复，不控制 CLI 内部取文件、组装模型请求或执行工具。Magpie 接管的模型请求由 Magpie 自己处理，不重复脱敏。原始历史不改写；指纹可跨请求匹配，明文还原表只在当次请求的插件进程内。不自动探测或注入系统代理，保留用户明确配置的网络环境。
- **Trace 与用量**展示实际消息、工具、注入块、缓存命中和费用字段。动画随真实阶段启用情况变化。外部 Agent 的 Astrism 注入与其私有提示词/历史分开显示，未知量明确标为未知。热力图统计 Astrism 经手的原生请求和外部 Agent 轮次；外部一轮可能有多个内部模型请求，不假装知道调用次数。缓存 Token 属于输入的子集，不重复加到总 Token。

源码：[IRIS 功能图](src-tauri/src/commands/project_arch.rs)、[IRIS 前端](packages/iris/ui/index.js)、[Spark](packages/spark/)、[网关](src-tauri/src/plugins/gateway.rs)、[外部用量](src-tauri/src/plugins/gateway/external_usage.rs)、[Polarizer](packages/polarizer/)、[Trace](src/scripts/views/trace.js)。

### Trail 与代码审阅

改动归属由 Astrism 从实际完成的工具事件和请求元数据自动记录，不要求 Agent 自己声明，也不从当前会话模型猜历史编辑者。Trail 是这类变更证据的持久来源，Lumen 的改动归属、对话改动卡与 Git Diff 读取对应数据，不另外复制成多份账本。实际模型和请求模型要区分；磁盘监听事件或无法唯一对应的历史改动标记为外部或未知。合并后的差异若含不同来源，应展示能够核实的来源和未确认部分，不向整份文件套用最后一次模型。

Diff 行内评论对应真实的文件、旧/新行、原始选区与实际工作树。项目级入口也应允许选择真实接收会话；对历史改动不静默切到另一份文件或伪造当前行号。未发送批注保存在本机，只有完成发送操作才清除草稿。读取使用完整的每文件差异；分页/折叠不丢失原始证据。

## 5. 开发时优先复用的入口

| 需求 | 从这里开始 |
|---|---|
| 文件浏览、预览、编辑 | [project_files.rs](src-tauri/src/commands/project_files.rs)、[file_preview.rs](src-tauri/src/commands/file_preview.rs)、[project_editor.rs](src-tauri/src/commands/project_editor.rs)、[Hashline](src-tauri/src/commands/aureole_hashline.rs) |
| LSP 导航、一键配置 | [lsp.rs](src-tauri/src/commands/aureole_agent/lsp.rs)、[discovery.rs](src-tauri/src/commands/aureole_agent/lsp/discovery.rs)、[project-lsp.js](src/scripts/views/project-lsp.js) |
| Run/Build/Test、命令、调试 | [project_terminal.rs](src-tauri/src/commands/project_terminal.rs)、[project-tasks.js](src/scripts/views/project-tasks.js) |
| Diff、提交、PR/CI | [git-review.js](src/scripts/views/git-review.js)、[github-checks.js](src/scripts/views/github-checks.js) |
| 连接外部 Agent、模型选择、强度 | [适配器](packages/adapter-runtime/)、[ACP transport](src-tauri/src/commands/herdr/acp_transport.rs)、[herdr-models.js](src/scripts/views/herdr-models.js)、[aureole-effort.js](src/scripts/views/aureole-effort.js) |
| 群聊与并行任务 | [rooms.rs](src-tauri/src/commands/stella/rooms.rs)、[galaxia.rs](src-tauri/src/commands/stella/galaxia.rs) |
| Stella 工具和跨项目查证 | [stella.rs](src-tauri/src/commands/stella.rs)、[内置产品指南](src-tauri/builtin_docs/astrism-guide.md) |
| 旁聊、开发浏览器 | [side_chat.rs](src-tauri/src/commands/side_chat.rs)、[webdev.rs](src-tauri/src/commands/webdev.rs)、[side-browser.js](src/scripts/views/side-browser.js) |

## 6. 维护原则

**未经用户明确同意，禁止擅自新增改变实际使用方式的限制。** 包括但不限于固定执行时间、轮次/移交次数、无依据的上下文或历史截断、只允许特定厂商/模型/目录的名单、通过关键词剥夺工具、额外的审批和前置步骤、强制重做计划或人为判定任务完成。不能将这些产品决策藏在内部实现、默认值、测试或所谓优化中。需要分页或资源预算时保留真实数据及后续访问方式，不能静默删除；确实受外部协议、模型或运行环境约束时，应如实反映实际能力，不凭猜测增加限制。若确有新的产品限制需求，先说明影响及替代方案并获得用户同意。旧测试不得成为恢复未经批准限制的理由。

1. **先找已有能力，再实现新增功能。** 从用户实际入口追到现有组件、调用链及数据所有者。优先复用并删掉重复实现；只有新抽象确实消化复杂性才增加它。
2. Agent 能简单、自然地做出的语义判断，让 Agent 做。程序提供工具、真实事实、确定性执行与数据一致性，而非写一堆关键词和硬编码规则来替代模型。
3. **测试是验证功能能正常运行，不是固定功能的实现方式。** 从真实入口验证使用者能得到预期结果：能否启动、完成正常流程、保存/恢复数据、正确反馈结果。测试以公开的行为契约为依据，不把私有函数、固定调用序列、提示词字面内容、硬编码阈值、某种目录或内部结构当作必须保持的行为。用户调整功能或实现后，删除或改写不再成立的旧测试；不要为了让旧测试通过而恢复已删除的限制。真正的编译失败或用户可见回归应解决，而不是用删测试证明已完成。模拟模型/浏览器测试与真实供应商或 Windows 安装验证分开陈述，不为增加测试数量写测试，不把 CI 通过等同于功能验收。
4. 1.0 前优先简化内部接口，不长期维护相互重复的旧实现；已有用户数据需要迁移时一次性处理，避免静默丢失。不要仅按文件行数决定拆分。
5. 界面延续既有设计语言，重用组件和交互。常用功能直接可见，次要操作适当收纳；说明文字写入指南或必要的帮助提示，不把界面变成文档。
6. 修改架构决定时同步维护本文相应小节；新增用户操作更新产品指南；具体 API 说明留在实际拥有它的模块。无需复制整篇文档到每个 Skill 或每次模型请求。

# Astrism 产品与使用指南

本指南随 Astrism 构建发布，描述该版本产品行为，不是当前机器状态或用户项目的记录。实际可用性以当前设置、已安装 Agent、模型网关、连接状态及项目工作树为准。各节以稳定主题编号供 Stella 按需查阅。

## overview | 产品介绍与设计目的
关键词：Astrism|Astra|Prism|介绍|是什么|定位|本地优先|Windows|架构|项目|harness|产品

Astrism（Astra + Prism，星与棱镜）是面向 Windows 的本地优先多 Agent 桌面工作区（harness），以项目为协作边界，将已经安装的外部 Agent、内置 Aureole Agent 与 Stella 总控统一组织到一个界面。它不是新训练的大模型，也不是购买后自动附赠各家 Agent 额度的服务。旨在减少反复切终端、复制上下文和手工派发的成本，通过局部状态、按需记忆及独立会话节约上下文，实际费用取决于用户配置的外部 Agent 和模型供应商。主要数据和项目操作在本地；配置外部模型或网关时仍会向相关服务发送必要的请求，并不意味着完全离线。
技术架构为 Tauri 2 / Rust 后端 / 原生 ES Modules 前端。项目工作台 Project Hub、Stella 与 Galaxia 负责组织协作，Herdr 承载外部 Agent，Aureole 原生通过共享模型网关调用已配置模型（Magpie 为可选路由）；插件公共服务提供状态、记忆、可视化与输入辅助。详见其他主题。

## project-chat | 项目绑定与统筹群聊入口
关键词：群聊|蜂巢|项目绑定|项目文件夹|文件夹|最近|侧栏|Project Hub|新建|统筹群聊|看不到|入口|worktree

在主工作区左侧先切换到「文件夹」分组（「最近」视图按对话展示，不显示项目文件夹行）。尚未添加目录时，点击「添加文件夹」选择已有目录或新建文件夹。点击项目文件夹的图标/名称进入 Project Hub，折叠箭头仅展开/收起会话。右侧有 Lumen、Worktree、群聊 三个页签，若收起则先展开。选「群聊」→「新建项目统筹群聊」，填写名称、目标及成员等，创建后可「进入群聊」。项目群聊直接归属该目录。无已启用 Agent 时先到「插件」启用所需 Agent。若已建普通群聊，可在群聊设定中检查绑定的项目目录；绑定前不要假设两者相同。普通新会话也可从文件夹行的 + 创建。
群聊成员各有独立会话、模型及推理配置。成员职责可留空，应用不会按 Agent 类型预设分工。打开成员档案可填写或清空职责。成员共享项目目录，各自保留上下文，应用不会自动为每位成员创建 Git worktree。需并行修改同一仓库时，先规划分工或手动创建并选择适当的工作树。参见 galaxia-routing 与 git-review。

## galaxia-routing | 群聊发言、协作与独立会话
关键词：Galaxia|群聊|蜂巢|@all|@成员|@|接力|自动回复|消息|上下文|独立|分工|工作树|NO_REPLY|Stella

在群聊发言时用 @成员显示名 或 @all 精准指定响应对象；开启「主动 @ 接力回复」后成员的有效 @ 可触发后续接力（有轮次/循环控制），关闭接力不妨碍用户主动 @。未点名时由 Stella 协调判断；模型网关未配置时应直接 @ 群成员。成员独立会话只接收协作所需的上下文，续轮基于增量看板，不自动把全量历史同步给所有人。群聊内部转录不污染普通会话侧栏。成员完成无需客套回应时可用 [NO_REPLY]；失速监控、空回复一次补充与真实执行超时不是同一机制。如果是单纯问界面怎么用，不必为了回答另派代理。明确需要并行执行时再使用 Galaxia/Dispersion。Aureole 可以用 group_chat_list、group_chat_create、group_chat_inspect 和 group_chat_send 操作当前项目中的普通群聊；派发独立子任务用 galaxia_disperse，可指定实际模型。
群聊删除或清空会取消在途运行，但不撤销已完成的磁盘改动。开始并行写之前确认实际工作树与成员职责。

## agents | Stella、Aureole 与外部 Agent 的区别
关键词：Stella|Aureole|Aster|Native|Astrism Native|Agent|总控|内置|原生|Alma|CLI|Magpie|模型|附件|切换|调度

Stella 是个人搭档/项目总控：读项目信息、文件、Git 与会话，问答、规划及协调。当用户明确要求改代码、跑命令或协作时给出执行计划供确认；Stella 不等同于独立的内置 Agent Aureole。普通项目或临时会话中新建并选择 Aureole，从模型网关共享目录选择模型。Aureole 在 Rust 后端直接运行函数调用工具循环，有自己的本地会话与历史、逐次审批和取消能力，不要求 Herdr、MCP 或外部 Agent CLI；推理使用配置的 OpenAI 兼容提供方或可选 Magpie，需要模型网关及正常模型额度。当前不支持附件或切换到外部终端；普通 Aureole 会话可在运行中补充条件，参见主题 aureole-collaboration。Stella/Galaxia 可调用 Aureole 的只读协作入口。
外部 Agent 包括 Claude、Codex、Antigravity、Pi、OMP、DSH 及已配置的自定义代理；插件启用不保证 CLI 已安装或所选模型可用。通过「设置 → 模型网关」管理多个提供方的 API 地址、密钥、目录与本机用量；Magpie 默认关闭，启用时接管模型目录和推理路由；关闭后恢复原生提供方配置。外部 CLI 的权限与可用性仍通过插件配置。


## aureole-collaboration | Aureole 目标、计划与用户提问
关键词：Aureole|Aster|/goal|/plan|Plan|Default|目标|计划|确认|插话|提问|Hypernova|超新星|上下文|request_user_input

普通 Aureole 会话可用 /goal 内容 置顶当前目标，/goal clear 清除；目标不是额外一次推理，也不替代实际用户消息。底栏 Default/Plan 或 /plan、Shift+Tab 切换协作方式；Plan 只读查证、澄清并提出实施计划，不修改文件。遇到需要用户选择的关键问题会弹出结构化回答区，全部问题答完才能提交；不要把密码、令牌等敏感信息填入回答。非敏感问答保留在会话上下文。只读的外部协作入口没有用户提问界面。

计划卡的「当前上下文执行」或「新开上下文执行」接收当前审核的实际计划文本和对应工作目录。普通 Goal/Plan 由 Aureole 自己保存，不依赖 Hypernova 或 Lumen。新开上下文保留目标和已确认计划，并沿用原选定模型及权限；写文件和命令仍按权限逐次审批，不因接受计划而自动授权。普通轮次插话在安全边界进入当前推理，尚未执行的旧操作会被废弃，已经执行的操作不会回滚；轮次结束后请直接发送新消息。Hypernova 是 Aureole 的持续工作模式：使用普通 Plan 和 grill-me 对齐，审核后仍运行同一个 Aureole Core 工具循环。Agent 自行选择 Galaxia 委派、项目群聊、模型路由或定时唤醒；执行期间可像普通 Aureole 一样插话。批准执行即允许本次任务使用实际工具，不再另外设置写入和网络开关。执行期间暂不开放 IRIS，结束后可按需生成报告。不要把插话误当作已完成的修改。

## aureole-tools | Aureole Hashline 与原生 LSP
关键词：Aureole|Aster|Native|Hashline|hash line|行哈希|读文件|改文件|revision|LSP|语言服务器|定义|引用|Hover|符号

Aureole 的 read_file 返回当前工作树 UTF-8 文本的行号、内容哈希和整文件 revision；分页时使用 next_line 并传入同一 revision。write_file 需逐次审批，现有文件必须使用 mode=edit、revision 及行锚点执行替换/插入/删除，新文件使用 mode=create，不覆盖现有文件。保留 LF/CRLF；文件发生变化或锚点失配时先重新读取，不模糊匹配、不绕过审批。Stella 的读文件工具仍保持原有格式。
Aureole 每轮优先读取当前工作目录的 `AGENTS.md`，缺失或为空时使用 `agent.md`，最多加载 6,000 字。项目技能列出 `.agents/skills/<名称>/SKILL.md` 的名称，按需读取正文。主聊天直接声明当前可用工具的名称与参数结构；`load_tools` 仅按需补充精简过的字段说明，不是启用工具的前置步骤。明确设置工具白名单时直接提供允许的工具。只读协作保持独立上下文，沿用项目规则和 Aureole 的记忆开关，不自动读取主聊天历史。Trace 按请求展示实际工具清单及消息和工具定义的 JSON 字符数。

在专业模式工作台或 Aureole 插件设置中打开「LSP」。勾选当前项目需要的服务器并点「一键配置」，会保留已有设置并补充选中项。「验证连接」实际启动服务器，显示握手结果和能力。未安装时按提示安装后重新扫描，已发现可执行文件也需要验证连接。只在信任的项目中启用项目内启动器。编辑器和 Aureole 共用这套配置。

Aureole 的 lsp_query 通过原生 stdio LSP 查询定义、引用、Hover、文件符号。自动查找 PATH 中常见语言服务器，也可在「插件 → Aureole → LSP 语言服务器（JSON）」配置程序、参数、语言和扩展名，workspace 可省略（全局）或指定目录。支持项目相对路径、命令和绝对路径，外部依赖定义和引用返回绝对路径。查询行列是 0 基 UTF-16，当前每次启动并关闭服务器，不常驻索引；未安装对应服务器时提示安装或配置。

## project-workbench | 专业模式工作台、编辑与项目任务
关键词：专业模式|文件树|源码|编辑|保存|工作台|Run|Build|Test|Debug|调试|终端|布局|分隔线|失败日志

打开项目、关联工作树或项目对话。通过顶栏「文件」「源码」「Diff」「终端」显示相应面板，用图钉固定并排布局，拖动分隔线调节尺寸。窄窗口用顶栏切换。布局按工作目录记忆，恢复时不会启动任务。
在文件树打开可编辑文本。Ctrl+S 保存，Ctrl+F 查找替换，Ctrl+G 跳行。未保存的修改保留在当前应用内，退出前请保存。若检测到磁盘内容变化，先点「对比磁盘」核对，重新加载会放弃缓冲区修改。配置 LSP 后 F12 转到定义，Shift+F12 查看引用，Ctrl+Shift+O 列出文件符号，Alt+← 返回。
「运行」「构建」「测试」「调试」在当前项目或工作树的终端中执行。任务设置可以查看检测到的命令并逐项覆盖，留空恢复自动检测。运行前先保存源码，核对目录并确认项目信任。调试使用实际调试器的终端命令，例如 node inspect index.js 或 python -m pdb main.py。缺工具时按提示安装或配置命令。终端显示运行状态和退出码，点「问题」中的位置打开文件。点「交给 Agent」检查日志、磁盘源码和接收会话，移除敏感信息后再确认发送。

## file-preview | 项目文件和对话文件预览
关键词：文件预览|图片|PDF|Word|Excel|PPT|本地链接|文件管理器|默认应用|浏览器打开

单击项目文件树或对话里的文件链接即可预览源码、常见图片、PDF 页面以及 DOCX/XLSX/PPTX 的正文、表格和幻灯片文字。右键能打开、复制完整路径、使用默认浏览器打开；预览内可定位到文件管理器或使用默认应用打开原文件。Office 内嵌预览侧重内容查看，完整排版与编辑使用原应用。

## aureole-skills-webdev | 内置 Skills 与开发浏览器
关键词：Aureole|Skill|技能|grill-me|grill-with-docs|diagnosing-bugs|code-review|handoff|improve-codebase-architecture|旁聊|浏览器|WebDev|localhost|DOM|控制台|网络|截图

普通 Aureole 会话可在输入框用 /技能名，或让模型根据任务选择内置 Skill。read_skill 只加载选中的指导全文，不会自动扩大工具权限。内置 grill-me 用于对齐，grill-with-docs 用于领域术语与决策，diagnosing-bugs 用于复现定位，code-review 用于审查，improve-codebase-architecture 用于发现架构改进点，handoff 用于交接精简上下文，galaxia-collaboration 指导实际委派与协作，iris-visualization 指导功能地图、轻量组件与 Boost 报告。这些都是可选工作方法，不强制用于所有轮次。

Windows 会话右上角「··· → 开发浏览器」打开独立 WebView2 面板，可手动浏览 HTTP(S) 页面、返回、前进和刷新。Aureole 原生 webdev 工具可在同一会话打开的本机开发页面使用 navigate、snapshot、inspect、diagnostics、click、type、reload、screenshot；普通导航和读取无需额外审批，点击与输入沿用当前会话权限。diagnostics 提供控制台与网络状态，截图保存真实 PNG 路径（不自动作为模型视觉输入）。浏览器不继承用户系统浏览器的登录数据；外部页面不能调用主应用 IPC。首版仅本机开发页面可由 Agent 操作。

「··· → 旁聊」在主任务运行时开启独立临时讨论，仅继承打开时的可见上下文，不会自动插入主对话；可单独停止，点击引用才把回答加入主会话未发送草稿。

## aureole-cli-terminal | Aureole 终端客户端与项目终端
关键词：终端|TUI|CLI|Aureole|PowerShell|PTY|命令行|aureole.exe|会话恢复|项目终端

Windows 发布构建同时提供独立控制台程序 aureole.exe；从项目目录启动，使用 --models 查看模型网关内可用模型，-C 项目目录 --model 模型ID 启动对话。--sessions 列出终端会话，--resume 会话ID 恢复，/help 查看交互命令。终端复用 Aureole 原生工具、/goal、/plan、按需 Skill、流式输出、Lumen 上下文、Hook 和交互审批；权限默认继承原配置，也能明确指定 confirm、readonly、acceptEdits、yolo。CLI 只读取桌面配置，拥有独立会话元数据。交互式终端默认使用全屏 TUI；--plain、单次和非交互调用使用普通命令行模式。Iris 图形、Galaxia 派发及开发浏览器仍使用桌面版。

Astrism 桌面项目对话的「··· → 项目终端」启动本地 Shell（Windows 默认 PowerShell），支持真实 PTY/ConPTY、ANSI 颜色、键盘输入、Ctrl+C、调整大小。终端独立于 Agent 会话，按来源对话保活；切换对话或视图不会结束，返回时恢复终端与滚动历史。最小化保留运行状态，关闭当前终端会结束对应 Shell 或任务；有意分离的后台进程可能继续运行。此终端由人直接操作，Aureole 仍使用原生 run_command 工具。

## galaxia | Galaxia 三级星图与 Dispersion 分光
关键词：Galaxia|Dispersion|星图|分光|色散|子代理|委派|协作|并行|confirm|auto|3分钟

Galaxia 是多 Agent 集群协作、任务追踪与星图，不是等同于 Stella 或群聊的单一代理。总星图在 Stella 顶栏，项目星图在 Project Hub，对话星图在会话的 Galaxia 右侧栏。Dispersion 根据目标拆分可并行执行的子任务、选择 Agent、委派和收集结果；confirm 模式先预览确认，auto 模式自动推进，仍须遵守相应工具/权限策略。群聊是绑定项目的独立成员消息板；它可借助 Galaxia/Dispersion 委派，不意味着每条群聊消息都会启动分光。可用的 Agent、模型与运行状态需要实时检查。
Galaxia 的失速监控与任务轨迹用于发现工作停滞；3 分钟监控、10 分钟冷却、最多三次的提醒机制不等于杀死执行进程或整轮响应时限。具体执行等待与取消详见 execution-timeout。

## plugins | Lumen、Mirage、Spark、Iris 与 Hooks
关键词：插件|Lumen|Mirage|Spark|Iris|Hook|MCP|记忆|状态|输入预测|可视化|账本|工具

Lumen 是项目级 + 会话级双层状态账本，记录需求、当前状态、工作轨迹及架构缓存；项目工作台和对话侧栏可查，实时上下文按配置填充。Mirage 是长期记忆和中英文混合 BM25 检索，并有睡眠整理、预览及溯源；不要把长期记忆当作当前项目事实。Spark 辅助下一句输入预测，Efficient 基于 Lumen 和精简结果，Boost 使用更完整上下文。Iris 支持 Light/Standard/Boost 三档可视化沙箱、实时编辑跟随与项目逻辑图。点击项目或项目会话顶栏「功能地图」，也可从项目文件进入。首页先显示功能、用途和实现线索。展开卡片可核对源码、关联项目需求/会话、去当前项目群聊或给 Stella 附上这一项；附件不会自动发送。也可切换模块关系、调用链和目录依赖。选择起点后用「追到…」定位下游目标，点文件行号查看调用现场。调用链来自静态源码分析，动态绑定、条件分支与运行时顺序需另行核实。各能力须看插件开关与模型配置。
Agent Hooks 统一生命周期联动（MCP Bridge 的「自定义 Hooks」页签）；支持按规则拦截工具或命令，不把 prompt 和工具入参传给外部 Hook。外部 Agent 可经本地 MCP Bridge 使用 8 项插件工具：Galaxia 列表/分光/交接，Lumen 读取/更新，Mirage 检索，Iris 渲染/编辑意图；Aureole 直接复用同一插件工具实现而不经 MCP HTTP。文档查阅本身是内置只读工具，与插件记忆无关。

## connections | Herdr 保活、ACP 解析与兼容回退
关键词：Herdr|ACP|连接|保活|终端|解析|OMP|DSH|Antigravity|Claude|Codex|Pi|fallback|恢复|适配器

对于未绑定的新外部对话，Herdr Core 托管后台进程，支持的 ACP v1 代理通过独立 stdin/stdout 提供回复、思考、工具事件与一次性审批；不抓取终端画面来解析 ACP。切换页面不重启代理；退出 Astrism 释放后台进程，下次按原会话编号恢复。OMP 原生 omp acp、Antigravity agy acp（支持版本才可用）、DSH 的 dsh --profile acp；Claude/Codex/Pi 需在插件配置已安装可信的 ACP 适配器绝对路径。具体能力、恢复方法、模型/思考/权限必须由代理确认；Codex ACP 当前仅支持可验证的只读模式。
内置托管 Agent 的既有 CLI 对话、不兼容配置或探测失败可继续原连接，新对话也可关闭 ACP 探测；只有建立 ACP 会话或提交消息之前的探测阶段能回退，一旦开始建立会话或发送消息，错误应报告而不会从另一连接重发。自定义 agent.json ACP 插件（transport 为 acp）不适用此回退：其模型目录来自清单 models，权限下拉的 value 直接作为 ACP mode ID；所选 model、thought_level（category thought_level 或 id reasoning_effort）与 mode 必须通过 session/set_config_option（或 mode 的 session/set_mode）设置并经 currentValue/currentModeId 确认，未公开、未匹配或未确认会直接报错且不发送消息，也绝不改用 CLI 重发。需插件工具的外部 Agent 仍走 MCP，Aureole 与 Stella 内置工具不依赖该连接。不要从插件名称推断当前会话一定是 ACP。Herdr 的常规请求、ACP 保活、事件订阅、原生终端与被动状态查询统一使用连接目标选择规则：显式 hc 路径优先，HC_SOCKET 优先于旧 socket 变量，HC_SESSION 优先于旧 session 变量；明确指定的 socket 不跨目标回退。状态查询仅复用同目标的现有连接，或直连该目标已监听的 socket，不启动 hc；未连接时返回未知状态。

## agent-live-status | Stella 直接查询 Agent 实时状态
关键词：实时状态|Agent状态|工作中|空闲|等待审批|运行中|断线|状态查询|状态上报|OSC7501

问某个 Agent 在不在运行、是否等待许可或连接是否断开时，Stella 可调用 `query_agent_status`，按 Agent、准确的项目工作目录、会话 ID 或群聊房间/成员 ID 查询。不需要另给 Agent 发消息、读取会话内容或消耗额外 Agent 推理额度。Herdr 外部终端使用 Agent 的 OSC 7501 结构化状态与终端生命周期；面板会话用实际轮次控制与待审批回调，已确认完成的 ACP 会话还核对保活连接与 Herdr Relay；Aureole 无活跃本地轮次时为应用内空闲。不兼容 CLI、未上报状态或当前连接不可用时返回 unknown/not_connected 等，而不是凭最后一句回复猜测。Galaxia 群聊与星图状态属于调度/任务记录，不等同于模型当前输出或任务实际完成；注意状态来源、观察时刻与最后已知变更时刻。查询不会启动 Agent 或重新提交消息。

## permissions | 权限、审批与安全边界
关键词：权限|审批|确认|只读|confirm|readonly|attachment|命令|写入|MCP|Hook|安全|拒绝

不同外部 Agent 的权限档位不完全相同，使用插件/会话当前显示且实际被供应商或适配器确认的方式；ACP 的审批通过代理事件进入现有审批 UI。Aureole 的 confirm/inherit 写入、本地命令、状态变更及实际委派需要逐次审批；readonly 不允许这些变更。Aureole 文件写入校验当前项目真实路径与敏感文件，命令以 argv 执行，但仅指定工作目录不是操作系统沙箱。Aureole 不会因为有模型提供的标记就自动授权操作。Aureole 无用户审批界面的协作调用只能只读。
用户批准 Stella 的计划、工具的具体审批和第三方发布是不同环节。用户取消或拒绝后不要自动重发。检查实际工作树、命令、目标和影响再批准；自定义 Hooks 拒绝时不得绕过。项目共享目录和 Git worktree 都不是权限隔离或沙箱。查询和说明无需先发起执行任务。

## git-review | Git Worktree 与代码审阅工作流
关键词：Git|Review|审阅|diff|worktree|工作树|分支|批注|暂存|Commit|Push|PR|合并|清理

项目或项目会话顶栏点「Git」可审阅差异、暂存、Commit、Push，可新建分支并从「PR / CI」页开 PR。主工作树以本地记录的远端默认分支为目标，关联工作树以主工作树当前分支为目标。优先使用 GitHub origin，未设 origin 时识别唯一远端。左侧「调用链路透视」展示最近 80 条 Agent 调用，重启后仅保留已结束调用的摘要，可手动清空。

「Diff」或「Git」中的「PR / CI」可查看同仓库当前分支的 PR、评审和讨论、合并状态、Checks 与 Actions。已登录的 GitHub CLI 需要相应仓库和 Actions 读取权限。点「失败日志」查看该次尝试的失败步骤，长日志显示末尾。只有本地与远端提交一致时才提供源码定位。点「交给 Agent」可核对并编辑评论或日志，确认发送给对应会话。查询不会推送或合并代码。

Project Hub 顶栏的 Worktree 页签可查看与管理仓库工作树；需要独立分支和目录时显式创建并选择工作树。群聊不会为成员自动创建工作树。对话中的改动卡可以查看该次历史差异，也可切换到当前真实 Git Diff（未暂存、已暂存、已提交）。点行、Shift 点或拖选，在对应代码行下方填写批注；删除行和新增行的行号分别记录。未发送的批注会保存在本机。从项目工作树面板直接打开也可以选择实际接收会话，发送失败时保留批注。若文件或差异已变动，检查定位后再发送。

Trail 自动记录 Astrism 实际观察到的变更证据及会话、Agent、模型来源，并在改动轨迹、对话改动卡和匹配的 Git Diff 改动块展示。实际模型只使用提供方真实返回的信息；仅有请求模型、来源冲突或无可核查证据时，不伪称实际模型。磁盘监听能发现改动但不能证明作者，外部或未知来源依然如实显示。
点「全部暂存」确认当前列表后批量暂存，或点文件旁的「＋」暂存整个文件，点「−」取消暂存。同一文件有两种改动时会先确认。Commit 仅提交已暂存改动，Push 仅发布已提交内容，未提交改动可以留在本地，开 PR 不自动提交或推送；另有确认后的提交→推送→开 PR 组合。合并只快进到主工作树当前分支，不强推、不自动清理。已合并的干净工作树需另外确认才能清理，保留分支。具体按钮是否可用、目标分支与远端、当前脏文件以 Git 实时检查为准；拒绝或任一步失败都不继续执行。

## execution-timeout | 长任务等待、取消与失败语义
关键词：超时|等待|保活|空闲|idle|180秒|600秒|20分钟|30秒|取消|中止|重试|长任务|卡住

Galaxia 群聊成员、Stella 协调、Aureole 只读协作与 Galaxia 委派不再用 180 秒或 600 秒整轮截止。Herdr Core machine.exec 本身最多支持 600 秒，长协作改为 Astrism 持有本地 CLI 子进程及独立输出管道；普通对话的 Herdr/ACP 保活链路保持原样。CLI 连续 20 分钟 stdout/stderr 无数据，或模型网关连续 20 分钟无读取进展，才触发空闲保护；连接建立仍有独立的 30 秒上限。持续输出的任务可跨过旧时限，完全静默的工具调用或推理最多等待 20 分钟。非协作定时任务和旧短请求原超时不变。
清空/删除群聊或中止相应 Galaxia 运行会取消其持有任务与进程（Windows Job / Unix 进程组），但不会回滚已完成的磁盘修改。超时、断线及未完整结束的模型流不得当作空回复自动重发；仅正常结束无可用回复的轮次保留一次补充请求。不要根据进程存在就认为有进展；先核查当前状态和错误再处理。

## troubleshooting | Stella 核实与故障排查
关键词：排查|故障|找不到|不能用|怎么用|文档|状态|修复|检查|版本|源码

本指南只说明随该构建发行的产品行为。若用户问 Astrism 操作/模块区别，先按主题查指南，再参考当前界面或用户提供的截图。若问本机实际情况，进入 work 模式按需使用只读工具核实。Agent 当前状态使用 query_agent_status 查询，不把历史或调度记录当成实时状态；list_projects 可查看工作区已知项目或按关键词搜索，必要时读取指定项目源码和 Git 状态。不要将说明中的入口、已安装 Agent、插件启用、模型可用、会话连接方式或文件路径当现场事实。用户仅需指导时，不要派 Agent 盲改代码或执行命令。
若证据与本指南冲突，指出实际观察与版本差异；缺乏证据时说尚未核实。明确要求修复后再根据实际问题提出精简的执行方案、检查权限与工作树、经用户确认派发。开发切入点见仓库 README，不应要求用户机器安装源码才能查询此指南。

## stella-context | Stella 人格、上下文与按需记忆
关键词：人格|SOUL|AGENTS|USER|MEMORY|上下文|索引|记忆|检索|token|额度|自然|Stella

Stella 已有身份（名称与头像）和本地档案：SOUL.md 管表达风格，AGENTS.md 管协作规则与分工，USER.md 管用户偏好；MEMORY.md 是已有记忆的档案表示，不另建重复的身份或记忆库。新档案使用自然简洁、跟随用户语气、不机械赞美与堆砌标题的默认风格；已有用户编辑不会覆盖，档案页显示与当前内置默认版本的差异。Stella 初始不预选任何模型，用户需手动选择。
Stella 由模型自主判断当前轮次是普通聊天（chat）还是工作任务（work）：普通聊天直接回复，不暴露工具列表；当模型判断需要查本机项目、文件、Git、Agent 状态、会话、记忆、产品指南或给出执行计划时，主动选择 work 入口并开放只读工具与工作区上下文。Mirage 启用时从现有内存状态注入小段摘要与置顶/近期单行索引，需要细节时由模型按需调用 recall_memory；Lumen 由模型在 work 模式下按需调用 read_project_lumen 获取。所有写入与任务派发仍需经用户确认。


## iris-feature-map | 功能地图、源码依据与 Aureole
关键词：功能地图|能力清单|源码依据|Iris|Aureole|群聊关联|功能卡|怎么看项目实现

在项目栏点「功能地图」。先看功能名和用途，再展开看「怎么实现」。源码引用只有能定位到当前工作树的文件和唯一锚点才提供行号；文件级引用会注明。源文件、分支或说明在查看后变更时要重新打开卡片。模块关系和调用链是静态分析，不等同于运行结果。

项目可以在 `.astrism/features.json` 声明稳定 ID。例如：
```json
{"version":1,"features":[{"id":"health","title":"健康检查","purpose":"确认服务是否就绪","evidence":[{"path":"server.py","anchor":"def health():","note":"读取就绪状态的处理函数"}]}]}
```
路径必须在项目内；锚点是源文件内唯一的一段字面文本。没有清单时优先使用 README 功能段落，其次识别常见 HTTP / 程序入口或 package.json 脚本。没有依据时保持未知，不把一个目录猜成一个功能。功能列表不调用模型。「让 Magpie 解读依据」解释单卡；「理解项目」可预览此工作树的一页源码符号、文档摘要和可用的静态调用线索。只有再点「发送本页并生成功能候选」才使用已配置的 Stella 模型。候选只能引用该页可核对的源码，标明为 AI 推测；依赖文件变更会失效，不覆盖项目清单或本地修订。可继续下一页，不保证看到了全部业务逻辑。

「修订功能说明」与关联存在本机，不改源仓库；不同 worktree、分支和非 Git 项目分开。Lumen 文件活动按项目目录记录，并非分支归属证明。编辑意图不是写入成功。只有当 Git 快照和当前分支一致才显示匹配的脏文件；实时差异请看「查看项目 Diff」。

选「问 Stella」或关联群聊的「在群内讨论」，检查输入区的项目功能附件，然后自行发送；可点 × 移除。新建群聊仍需确认项目和成员。新建 Aureole 会话会建立关联、准备一条可编辑草稿，不会启动推理。Aureole 可按需加载内置工具 `iris_project_features`，分页读同一份项目功能目录，使用返回的 reference 查所选功能；`linked_here` 表示关联当前会话。该工具只接受当前项目，不走 MCP。Lumen 启用时还可参考匹配的活动与状态快照，原有写入审批不变。

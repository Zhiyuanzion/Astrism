# Astrism Hub Plugin API v2

插件开发者可以发布独立的 `*.hub.json` 包。用户可以在 Astrism 的插件市场中导入本地文件，或通过「从网址安装」打开 HTTP(S) 包地址，检查清单后安装。不需要修改 `src/plugins/registry.js`，也不需要重编译 Astrism。

## 包格式

参考可直接安装的 [example-notepad](../market/example-notepad/package-v2.json)。代码插件包含 `id`、`apiVersion: 2`、`version`、`name`、`description`、`permissions`、`entry` 及 `files`。入口也可以用 `code` 字符串提供；多模块包可通过相对路径导入文件，CSS 由可选的 `style` 字段指定。

入口导出 `activate(ctx)`，可选返回带有 `dispose()`、`refresh()` 的控制器。通过 `ctx.root` 挂载页面，`ctx.commands` 注册命令，`ctx.storage` 持久化状态，`ctx.settings` 管理设置，`ctx.events`/ `ctx.services` 提供扩展事件与服务。使用 `ctx.onDispose` 或 `ctx.listen` 释放资源。接口类型见 [SDK](hub-plugin.d.ts)。

下载安装包后，应用从本机插件目录加载实际 ES 模块和 CSS；启停、更新及卸载均由插件 host 和磁盘注册表管理。更新同 ID 的插件时保留设置和存储，并加载新版本文件。独立代码插件与主程序共享 WebView，请只安装信任的来源；SDK 声明不等于进程级沙箱。

## 原生能力

现有 Rust 插件与内置 Agent 协议实现仍以编译期模块提供，由通用宿主接口分发。官方适配器的市场包包含可下载的配置，CLI 安装和登录仍按原厂要求进行。自定义外部 Agent 可通过 ACP 官方目录或自定义 Agent 接入添加。V2 JS 包不支持动态 Rust ABI，也不声称可以替换宿主未提供的原生能力。

## 项目级扩展

代码插件可声明 `projects` 权限并使用 `ctx.projects.registerProfile(profile)`。项目页面展示可用的项目类型转换；转换结果保存在项目自身的 `.astrism/project-profile.json`，重启、禁用或升级插件不会将项目自动转回普通项目。主程序只提供通用项目页面插槽、可见入口、终端任务事件及项目文件服务。

`profile.panes` 提供任意项目面板，通过 `mount(root,project)` 取得项目上下文。插件数据通过 `project.read(key)` / `project.write(key,value)` 保存在项目下 `.astrism/extensions/<plugin-id>/<key>.json`；普通项目文件可通过 `list`、`preview`、`openFile` 使用现有文件预览。键为字母、数字、下划线或连字符。 `onRun(project,event)` 在项目任务开始、退出、失败或取消时接收真实状态，运行事件并不表示任意 Agent Shell 命令都属于实验；记录的输出为终端现有日志尾部。插件可以使用项目文件记录完整的参数、指标和产物。

参见 [Quaere](../market/quaere/) 的独立安装包。

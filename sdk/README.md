# Astrism Hub Plugin API v2

插件开发者可以发布独立的 `*.hub.json` 包。用户可以在 Astrism 的插件市场中导入本地文件，或通过「从网址安装」打开 HTTP(S) 包地址，检查清单后安装。不需要修改 `src/plugins/registry.js`，也不需要重编译 Astrism。

## 包格式

参考可直接安装的 [Astrism-Plugins](https://github.com/Zhiyuanzion/Astrism-Plugins)。代码插件包含 `id`、`apiVersion: 2`、`version`、`name`、`description`、`permissions`、`entry` 及 `files`。入口也可以用 `code` 字符串提供；多模块包可通过相对路径导入文件，CSS 由可选的 `style` 字段指定。

入口导出 `activate(ctx)`，可选返回带有 `dispose()`、`refresh()` 的控制器。通过 `ctx.root` 挂载页面，`ctx.commands` 注册命令，`ctx.storage` 持久化状态，`ctx.settings` 管理设置，`ctx.events`/ `ctx.services` 提供扩展事件与服务。使用 `ctx.onDispose` 或 `ctx.listen` 释放资源。接口类型见 [SDK](hub-plugin.d.ts)。

下载安装包后，应用从本机插件目录加载实际 ES 模块和 CSS；启停、更新及卸载均由插件 host 和磁盘注册表管理。更新同 ID 的插件时保留设置和存储，并加载新版本文件。独立代码插件与主程序共享 WebView，请只安装信任的来源；SDK 声明不等于进程级沙箱。

## 原生能力

现有 Rust 插件与内置 Agent 协议实现仍以编译期模块提供，由通用宿主接口分发。官方适配器的市场包包含可下载的配置，CLI 安装和登录仍按原厂要求进行。自定义外部 Agent 可通过 ACP 官方目录或自定义 Agent 接入添加。V2 JS 包不支持动态 Rust ABI，也不声称可以替换宿主未提供的原生能力。

### ACP 模型目录

通过清单的 agent.registryId 绑定 ACP 官方目录，通过 agent.runtime.catalog = "acp" 使用通用会话目录。需要渐进式模型选项的适配器可声明 agent.runtime.catalogDiscovery = "selected"：首次仅读取 ACP session/new 返回的实际模型与当前模型的强度；用户选中其他模型后，只请求该模型对应的配置。不要预设模型列表、强度、fast 或模式；也不要为了列出模型逐个切换全部模型。已安装的 registry 连接应使用同一启动器读取目录和发起对话。

## Marketplace directory

Each marketplace plugin lives in its own directory. The catalog points to package.hub.json (format=directory). The manifest lists relative files and assets as arrays and declares relative backend artifact paths; the host downloads those files and installs them through the existing Store. Develop optional plugins on the marketplace main branch, then fast-forward its release branch when ready. Astrism downloads from release; no tag, GitHub Release or ZIP is needed.

Astrism core modules are identified by builtIn in their package metadata. The default desktop build includes these modules locally; --market builds only optional plugins, and --all is used for testing. Core revisions follow the desktop build rather than the marketplace.

Increment the plugin manifest and catalog version when publishing a plugin change. Astrism checks the release catalog for a newer version and upgrades only when the user chooses Update.

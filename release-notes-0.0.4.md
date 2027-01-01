## 重要预发行版

Astrism 0.0.4 集中修复 Agent 会话、插件运行时、上下文管理和桌面体验中的问题。本版本暂不包含 Remote / 公网中继功能。

- **插件**：自研核心模块内置，外部 Agent 与可选扩展从独立插件市场按需下载；插件目录、资源、版本及更新流程统一。恢复内置头像与动画，减少重复加载。
- **Agent 与会话**：改进 ACP 会话衔接、模型配置和状态同步；Aureole TUI、Hypernova、目标与计划管理改进，Hypernova 可按需查询实际耗时。
- **上下文**：Lumen 项目上下文与压缩记录、Mirage 按需检索及稳定前缀，避免不必要的全量检索或上下文改写。
- **工作台**：设置页插件管理、文件预览、Diff、改动轨迹、调用链路与用量展示等修复。

Windows x64 提供安装包和便携包。预发行版本仍在迭代，建议保留项目和配置备份。

This prerelease excludes the experimental remote companion and relay. Other users can continue to install optional extensions from the plugin marketplace.

export default {
  id: "stella",
  name: "Stella 助手",
  version: "1.0.0",
  apiVersion: 2,
  author: "Astrism",
  category: "个人助手与编排",
  icon: "stella",
  accent: "blue",
  description:
    "个人 AI 搭档与本地工作台助手（Stella）：支持 Work / Chat 双模式切换、本地文件读写与命令执行、与 Agent 会话直接通信、长期记忆管理与定时任务。",
  permissions: ["settings", "commands", "services", "workspace"],
  services: ["stella"],
  fields: [
    {
      key: "showSidebarCard",
      label: "在侧栏显示 Stella 入口卡片 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
    {
      key: "defaultMode",
      label: "默认工作模式",
      type: "select",
      default: "work",
      options: [
        { value: "work", label: "Work（开放全部工作工具）" },
        { value: "chat", label: "Chat（纯对话，不加载工具）" },
      ],
    },
  ],
};

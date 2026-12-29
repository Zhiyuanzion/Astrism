export default {
  id: "local-links",
  name: "本地链接",
  version: "1.0.0",
  apiVersion: 1,
  author: "Astrism",
  category: "交互增强",
  icon: "local-links",
  accent: "blue",
  defaultDisabled: true,
  description: "让聊天中的本地文件链接支持单击用系统默认应用打开文件、双击打开所在文件夹并选中文件。",
  permissions: ["settings", "commands", "native", "services"],
  commands: ["delay", "open", "reveal"],
  services: ["localLinks"],
  fields: [
    {
      key: "doubleClickReveal",
      type: "checkbox",
      default: true,
      label: "双击打开所在文件夹",
      hint: "开启后单击打开文件、双击在资源管理器中定位文件；关闭后单击立即打开，不等待双击判定。",
    },
  ],
};

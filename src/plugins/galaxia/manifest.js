export default {
  id: "galaxia",
  name: "Galaxia 集群",
  version: "1.0.0",
  apiVersion: 1,
  author: "Astrism",
  category: "多代理协作",
  icon: "galaxia",
  accent: "gold",
  description:
    "多代理星图协作集群（Galaxia & Dispersion）：支持通过 Stella 主 Bot 或 /galaxia 发起色散拆解（确认后色散 / 全自动色散）、实时星图画布、Lumen 卫星态与子代理抽屉插话控制。",
  permissions: ["settings", "commands", "services", "workspace"],
  services: ["galaxia"],
  fields: [
    {
      key: "showTopbarButton",
      label: "在对话顶栏显示 Galaxia 入口按钮 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
    {
      key: "enableSlashCommand",
      label: "允许在对话中输入 /galaxia（兼容 /swarm）发起协作 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
    {
      key: "defaultDispersionMode",
      label: "默认色散模式",
      type: "select",
      default: "confirm",
      options: [
        { value: "confirm", label: "确认后色散" },
        { value: "auto", label: "自动色散" },
      ],
    },
  ],
};

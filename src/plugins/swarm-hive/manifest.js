export default {
  id: "swarm-hive",
  name: "Swarm",
  version: "1.0.0",
  apiVersion: 1,
  author: "Astrism",
  category: "多代理协作",
  icon: "swarm",
  accent: "gold",
  description:
    "多代理蜂巢协作网络（Swarm / Hive）：支持在对话中通过 /swarm 发起自主编排、查看 CLI 子代理协作树、切换蜂巢六边形拓扑图与实时插话引导。",
  permissions: ["settings", "commands", "services", "workspace"],
  services: ["swarm"],
  fields: [
    {
      key: "showTopbarButton",
      label: "在对话顶栏显示 Swarm 入口按钮 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
    {
      key: "enableSlashCommand",
      label: "允许在对话中输入 /swarm 发起协作 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
  ],
};

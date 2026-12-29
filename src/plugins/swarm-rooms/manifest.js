export default {
  id: "swarm-rooms",
  name: "多代理群聊",
  version: "1.0.0",
  apiVersion: 1,
  author: "Astrism",
  category: "多代理协作",
  icon: "galaxia",
  accent: "teal",
  description:
    "多 Agent 协同群聊（Swarm Rooms）：在独立群聊房间中拉入多个 Agent 成员，支持 @成员 点名、自动接力协作、独立模型/思考等级配置与项目目录绑定。",
  permissions: ["settings", "commands", "services", "workspace"],
  services: ["swarm-rooms"],
  fields: [
    {
      key: "showSidebarList",
      label: "在侧栏显示群聊房间列表 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
    {
      key: "defaultRelay",
      label: "新建群聊默认开启 @成员 接力 (true/false)",
      type: "text",
      default: "true",
      placeholder: "true 或 false",
    },
  ],
};

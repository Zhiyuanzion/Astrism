/** @type {import("../../sdk/hub-plugin").Manifest} */
const manifest = {
  id: "counter",
  apiVersion: 1,
  name: "进度计数",
  author: "Astrism",
  description: "记录已完成项目数，演示插件设置、命令和独立存储。",
  version: "1.0.0",
  category: "示例",
  icon: "compass",
  permissions: ["view", "settings", "commands", "storage", "events", "services"],
  services: ["exampleCounter"],
  fields: [{ key: "unit", type: "text", label: "计数单位", default: "项" }],
};
export default manifest;

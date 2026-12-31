export default {
  id: "iris",
  name: "Iris 可视化",
  version: "2.0.0",
  apiVersion: 2,
  author: "Astrism",
  category: "界面渲染",
  icon: "iris",
  accent: "violet",
  description:
    "三档可视化渲染引擎（Light 轻量声明式 / Standard 互动与状态持久化 / Boost 受限沙箱自定义界面），在对话流中安全呈现卡片、指标、可排序筛选表格、选项卡、清单、表单、SVG 图表与沙箱交互应用。",
  permissions: ["settings", "commands", "services", "copy", "native"],
  services: ["iris"],
  fields: [
    {
      key: "tier",
      label: "默认可视化档位",
      hint: "light：轻量声明式 / standard：互动 + 状态持久化 / boost：受限沙箱自定义界面",
      type: "select",
      default: "standard",
      placeholder: "light / standard / boost",
      options: [
        { value: "light", label: "Light · 轻量声明式" },
        { value: "standard", label: "Standard · 互动与持久化" },
        { value: "boost", label: "Boost · 沙箱自定义界面" },
      ],
    },
    {
      key: "enableInChat",
      label: "在对话流中启用 Iris 可视化",
      hint: "关闭后对话流中的声明式组件与 Boost 载荷将降级为可读文本/代码",
      type: "checkbox",
      default: true,
    },
    {
      key: "allowJsonFence",
      label: "允许 ui-spec / hub-ui JSON 围栏",
      hint: "将 ```ui-spec 与 ```hub-ui 代码块编译为 Iris 原生组件",
      type: "checkbox",
      default: true,
    },
  ],
};

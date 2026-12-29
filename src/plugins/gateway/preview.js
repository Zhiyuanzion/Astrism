export function preview(command, params) {
  if (command === "usage") return [];
  if (command === "test" && !params.url) throw Error("请填写 API 地址");
  return params.url ? [{ id: "direct/demo-model", display_name: "Demo model", owned_by: "direct", reasoning_levels: [] }] : [];
}

const TOOL_NAME_LABELS = {
  read: "读取",
  read_file: "读取文件",
  apply_patch: "修改文件",
  write: "写入",
  write_file: "写入文件",
  edit: "编辑",
  edit_file: "编辑文件",
  bash: "命令",
  shell: "命令",
  exec_command: "命令",
  shell_command: "命令",
  run_command: "执行命令",
  find: "查找",
  list_dir: "浏览目录",
  search_files: "搜索文件",
  lsp_query: "查询代码",
  request_user_input: "询问用户",
  load_tools: "查看工具说明",
  update_plan: "更新计划",
  read_context_history: "读取历史记录",
  iris_render: "Iris 渲染",
  herdr_delegate: "委派",
};

export function toolLabelByName(name, fallback) {
  const key = String(name || "tool").toLowerCase();
  return Object.hasOwn(TOOL_NAME_LABELS, key) ? TOOL_NAME_LABELS[key] : fallback || name || "tool";
}

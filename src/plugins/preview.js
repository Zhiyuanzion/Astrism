// Browser preview has no desktop package registry, files or native processes.
export function invokePreview(command) {
  if (command === "plugin_list" || command === "plugin_package_list" || command === "plugin_package_catalog") return [];
  throw Error("本机插件需要 Astrism 桌面应用");
}

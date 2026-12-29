export function preview(command) {
  if (command === "delay") return { delayMs: 500 };
  throw Error("预览不支持此命令");
}

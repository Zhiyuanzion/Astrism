/** @param {import("../../sdk/hub-plugin").Context} ctx */
export function activate(ctx) {
  let count = ctx.storage.get("count", 0);
  const title = document.createElement("h2");
  const button = document.createElement("button");
  button.className = "btn btn-sm";
  button.textContent = "记一项";
  ctx.root.classList.add("local-plugin-page");
  ctx.root.append(title, button);

  function paint() {
    title.textContent = `已完成 ${count} ${ctx.settings.get().unit}`;
  }
  function increment() {
    ctx.storage.set("count", ++count);
    ctx.events.emit("change", count);
    paint();
  }
  ctx.listen(button, "click", increment);
  ctx.commands.register("increment", "记一项", increment);
  ctx.settings.onChange(paint);
  ctx.services.provide("exampleCounter", { read: () => count });
  paint();
}

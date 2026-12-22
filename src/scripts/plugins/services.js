// Services disappear with their owner. Always resolve at the point of use.
const services = new Map();
function ready(name) {
  const entry = services.get(name);
  return entry?.owner.phase === "active" ? entry : undefined;
}
export const getService = (name) => ready(name)?.value;
export function provideService(owner, name, value) {
  if (services.has(name)) throw Error("服务已注册 " + name);
  const entry = { owner, value };
  services.set(name, entry);
  return () => {
    if (services.get(name) === entry) services.delete(name);
  };
}
export const serviceFor = (name) => ready(name)?.owner.id;

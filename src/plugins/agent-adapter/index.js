import { buildAgentDescriptor } from "../agents/factory.js";

export function activateAdapter(ctx, agent) {
  const acp = agent.adapter.transport === "acp";
  const descriptor = buildAgentDescriptor({
    key: agent.id, name: agent.name, supportsApprovals: acp,
    supportsStreaming: acp, supportsContinue: acp,
  }, () => ({}));
  ctx.services.provide("agent:" + agent.id, descriptor);
  ctx.commands.register("chat", "新建对话", () => ctx.workspace.open("newChat", agent.id));
  ctx.status("active", acp
    ? (agent.adapter.load_session ? "ACP v1 · 支持续接" : "ACP v1 · 进程内续接")
    : "CLI · 单轮文本");
}

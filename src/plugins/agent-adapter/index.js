import { buildAgentDescriptor } from "../agents/factory.js";

export function activateAdapter(ctx, agent) {
  const acp = agent.adapter.transport === "acp";
  const descriptor = buildAgentDescriptor({
    key: agent.id, name: agent.name, supportsApprovals: acp,
    supportsStreaming: acp, supportsContinue: acp, supportsAttachments: acp,
    permissions: Array.isArray(agent.adapter.permissions) ? agent.adapter.permissions : [],
  }, () => ({}));
  ctx.services.provide("agent:" + agent.id, descriptor);
  ctx.commands.register("chat", "新建对话", () => ctx.workspace.open("newChat", agent.id));
  ctx.status("active", acp
    ? (agent.adapter.load_session ? "Herdr 保活 · ACP v1 · 支持恢复" : "Herdr 保活 · ACP v1")
    : "CLI · 单轮文本");
}

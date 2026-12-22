import { createAgentPlugin } from "../agents/shared.js";
import { AGENT_DEF } from "./manifest.js";

export const { activate } = createAgentPlugin(AGENT_DEF);

import { createAgentPlugin } from "../agents/factory.js";
import { AGENT_DEF } from "./manifest.js";

export const { activate } = createAgentPlugin(AGENT_DEF);

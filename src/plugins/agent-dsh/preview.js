import { createAgentPreview } from "../agents/factory.js";
import { AGENT_DEF } from "./manifest.js";

export const preview = createAgentPreview(AGENT_DEF);

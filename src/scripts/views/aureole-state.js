import { api } from "../api.js";

// Ordinary conversation state, independent from the optional Hypernova mode.
export function createAureoleController({onUpdate, onError}) {
  const states = new Map(), pending = new Map(), busy = new Set();
  const put = state => {
    if (!state?.session_id) return null;
    const previous = states.get(state.session_id);
    if (previous && Number(previous.updated_at_ms) > Number(state.updated_at_ms)) return previous;
    states.set(state.session_id, state);
    onUpdate(state.session_id);
    return state;
  };
  const read = sid => {
    if (states.has(sid) || pending.has(sid)) return;
    pending.set(sid, api.aureoleGetState(sid).then(put).catch(e => onError(sid, String(e?.message || e))).finally(() => pending.delete(sid)));
  };
  const mutate = async (sid, task) => {
    if (busy.has(sid)) return null;
    busy.add(sid);
    onUpdate(sid);
    try { return put(await task()); }
    catch (e) { onError(sid, String(e?.message || e)); return null; }
    finally { busy.delete(sid); onUpdate(sid); }
  };
  api.listen("aureole-state-updated", ({payload}) => put(payload));
  return {
    read, state: sid => states.get(sid) || null, busy: sid => busy.has(sid),
    setGoal: (sid, goal) => mutate(sid, () => api.aureoleSetGoal(sid, goal)),
    setMode: (sid, mode) => mutate(sid, () => api.aureoleSetMode(sid, mode)),
  };
}

import { changeRelativePath, sanitizeVisibleText } from "./herdr-changes.js";

export function cleanOutput(value) {
  return String(value)
    // Node's readline redraws the last row before printing debugger events.
    .replace(/\x1b\[1G\x1b\[(?:0)?[KJ]/g,"\n")
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]/g,"")
    .replace(/\r\n?/g,"\n");
}

function location(cwd, match) {
  if (!match) return null;
  const [,raw,row,col] = match;
  const path = changeRelativePath(cwd,raw.trim().replace(/^["']|["']$/g,""));
  if (!path || !Number.isSafeInteger(+row) || +row<1) return null;
  return {path,line:+row,column:+col || 1};
}

export function taskLocation(cwd,text) {
  const line = text.trim();
  const python = line.match(/\bFile "([^"]+)", line (\d+)/);
  if (python) return location(cwd,python);
  const msvc = line.match(/^(?:\d+>)?(.+\.[a-z][\w+-]*)\((\d+)(?:,(\d+))?\)\s*:/i);
  if (msvc) return location(cwd,msvc);
  const source = line.replace(/^.*?\bat (?:.*?\()?/,"").replace(/^(?:-->|:::|❯|FAIL(?:ED)?|Error:)\s+/,"");
  const simple = source.match(/^((?:file:\/\/\/|[a-z]:[\\/]|\/)?[^()<>|:*?"\n]+\.[a-z][\w+-]*):(\d+)(?::(\d+))?(?=[: )]|$)/i);
  return location(cwd,simple || line.match(/(?:^|[\s(])((?:file:\/\/\/|[a-z]:[\\/]|\/)?[^\s()<>|:*?"\n]+\.[a-z][\w+-]*):(\d+)(?::(\d+))?(?=[: )]|$)/i));
}

export function debuggerStop(cwd,text) {
  const line = text.trim();
  return location(cwd,
    line.match(/^> (.+\.py)\((\d+)\)/i) ||
    line.match(/^(?:break(?: on start)?|step|exception|pause) in (.+?):(\d+)(?::(\d+))?$/i) ||
    line.match(/^(?:\*?\s*frame #\d+:|Breakpoint \d+|#\d+|> ).*?\bat (.+?):(\d+)(?::(\d+))?(?:\s.*)?$/i) ||
    line.match(/^> .+?\(\) (.+?\.go):(\d+)(?:\s.*)?$/i));
}

// xterm owns the full display. Keep a small plain-text tail for review and
// process complete lines so a split UTF-8 character or escape does not leak.
export function taskOutput(cwd,debug=false) {
  const decoder = new TextDecoder(), seen = new Set(), issues = [];
  let tail = "", pending = "", stopped = null, version = 0;
  function parse(raw) {
    const line = raw.trim();
    if (!line) return;
    if (debug) {
      const where = debuggerStop(cwd,line);
      if (where) { stopped=where; version++; return; }
    }
    const loc = taskLocation(cwd,line);
    const failed = /^(?:FAIL(?:ED)?\b|✗|✕|×\s|--- FAIL:|test .+ \.\.\. FAILED|(?:Assertion|Type|Syntax|Reference|Value|Runtime)?Error\b|error(?:\[[^\]]+\])?:)/i.test(line);
    if (!loc && !failed) return;
    const label = sanitizeVisibleText(line.slice(0,800));
    if (seen.has(label)) return;
    if (issues.length >= 3000) seen.delete(issues.shift().label);
    seen.add(label);
    issues.push({label,location:loc});
    version++;
  }
  return {
    feed(bytes,final=false) {
      const text = decoder.decode(bytes,{stream:!final});
      tail = (tail+text).slice(-24000);
      const rows = (pending+text).split("\n");
      pending = final ? "" : rows.pop().slice(-24000);
      for (const row of rows) cleanOutput(row).split("\n").forEach(parse);
      if (debug && pending) {
        const parts = cleanOutput(pending).split("\n");
        if (parts.length>1) { pending=parts.pop(); parts.forEach(parse); }
      }
    },
    issues,
    get log() { return sanitizeVisibleText(cleanOutput(tail).slice(-12000)); },
    get stop() { return stopped; },
    get version() { return version; },
  };
}

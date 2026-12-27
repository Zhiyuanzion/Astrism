// Local protocol peer used only by the Rust integration tests.
const assert = require("node:assert/strict");
const intro = JSON.stringify({ apiVersion: 1, name: "Fixture", description: "Offline test" });
const mode = process.argv[2];
if (mode === "cli") {
  assert.match(process.argv[3], /astrism-agent-adapter/);
  console.log(intro);
  process.exit(0);
}
let current = 0;
let rounds = 0;
const reply = (id, result) => console.log(JSON.stringify({jsonrpc:"2.0",id,result}));
const chunk = (text, sessionId = "s1") => console.log(JSON.stringify({
  jsonrpc:"2.0",method:"session/update",params:{sessionId,update:{
    sessionUpdate:"agent_message_chunk",content:{type:"text",text},
  }},
}));
require("node:readline").createInterface({input:process.stdin}).on("line", line => {
  const {method,id,params,result} = JSON.parse(line);
  if (method === "initialize") {
    assert.equal(params.protocolVersion,1);
    reply(id, {protocolVersion:1,agentCapabilities:{loadSession:mode==="load"}});
  } else if (method === "session/new") {
    assert(require("node:path").isAbsolute(params.cwd));
    reply(id, {sessionId:"s1"});
  } else if (method === "session/load") {
    assert.equal(params.sessionId,"s1");
    chunk("old replay");
    rounds = 1;
    reply(id, {});
  } else if (method === "session/prompt") {
    assert.equal(params.sessionId,"s1");
    current = id;
    const text = params.prompt[0].text;
    if (text.includes("astrism-agent-adapter")) {
      chunk(intro);
      reply(id,{stopReason:"end_turn"});
    } else {
      assert.equal(text,"round "+(++rounds));
      chunk("foreign","other");
      console.log(JSON.stringify({jsonrpc:"2.0",id:90,method:"session/request_permission",
        params:{sessionId:"s1",toolCall:{title:"test"},options:[{kind:"reject_once",optionId:"no"}]}}));
    }
  } else {
    assert.equal(id,90);
    assert.equal(result.outcome.optionId,"no");
    chunk("hello ");
    chunk(String(rounds));
    reply(current,{stopReason:"end_turn"});
  }
});

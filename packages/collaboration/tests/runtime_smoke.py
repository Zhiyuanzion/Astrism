"""Integration smoke for built collaboration executables. No provider credentials.

Usage: python packages/collaboration/tests/runtime_smoke.py <cargo-target>/debug
"""
import concurrent.futures as futures
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

class Client:
    def __init__(self, exe, host):
        self.p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf8')
        self.lock = threading.Lock()
        self.calls = {}
        self.host = host
        self.events = []
        self.index = 0
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def send(self, data):
        with self.lock:
            self.p.stdin.write(json.dumps(data) + '\n')
            self.p.stdin.flush()

    def run(self):
        try:
            for line in self.p.stdout:
                msg = json.loads(line)
                if "method" in msg:
                    if "id" not in msg:
                        if msg["method"]=="emit": self.events.append(msg["params"])
                        continue
                    try:
                        value = self.host(msg["method"], msg["params"])
                        if msg["method"] == "agent.turn" and msg["params"]["caller"] == "swarm":
                            for value_ in ({"type":"thinking","delta":"not room content"},
                                           {"type":"delta","delta":"worker"},
                                           {"type":"delta","delta":" completed","accumulated":"worker completed"}):
                                self.send({"id":msg["id"],"event":value_})
                        self.send({"id":msg["id"], "result":value})
                    except Exception as e:
                        self.send({"id":msg["id"], "error":str(e)})
                elif "event" not in msg:
                    f = self.calls.pop(msg["id"])
                    if "error" in msg: f.set_exception(RuntimeError(msg["error"]))
                    else: f.set_result(msg["result"])
        finally:
            for f in list(self.calls.values()):
                if not f.done(): f.set_exception(RuntimeError("plugin closed"))

    def call(self, method, **p):
        with self.lock:
            self.index += 1
            n = self.index
            f = self.calls[n] = futures.Future()
        self.send({"id":n,"method":method,"params":p})
        return f.result(timeout=12)

    def command(self, cmd, **p):
        return self.call("command", command=cmd, params=p)

    def close(self):
        self.p.stdin.close()
        try: self.p.wait(timeout=3)
        finally:
            if self.p.poll() is None: self.p.kill()
            self.thread.join(timeout=1)

def test(bin_dir,tmp):
    seen = []
    plugins = {}
    def host(method,p):
        seen.append((method,p))
        if method=="model.info": return {"available":True,"contextWindow":4096}
        if method=="agent.list": return [{"agent_type":"demo","name":"Demo","custom":True,"available":True,"enabled":True}]
        if method=="agent.turn":
            assert p["caller"] and p["prompt"]
            return {"reply":"worker completed","actual_model":p.get("model") or "fixture"}
        if method=="tools.list": return [{"type":"function","function":{"name":"inspect","parameters":{"type":"object"}}}]
        if method=="tools.call":
            assert p["name"]=="inspect"
            assert p["context"]["cwd"] is None, "global Stella must not acquire an implicit project"
            return {"answer":"abc"}
        if method=="model.chat":
            if not p.get("tools"): return {"content":"just a chat"}
            assert {"manage_memory","recall_memory","inspect"} <= {d["function"]["name"] for d in p["tools"]}
            if p["messages"][-1]["role"]=="tool":
                assert p["messages"][-1]["tool_call_id"]=="t1"
                assert "abc" in p["messages"][-1]["content"]
                return {"content":'found abc\n```stella-plan\n{"steps":[{"kind":"swarm","title":"planned room","members":["demo"]}]}\n```'}
            return {"tool_calls":[{"id":"t1","name":"inspect","arguments":"{}"}]}
        if method=="plugin.service":
            if p["id"] in ("mirage","lumen"): raise ValueError("optional plugin absent")
            return plugins[p["id"]].call("service",service=p["service"],params=p["params"])
        raise ValueError(f"unexpected callback {method}")
    try:
        for name in ("stella","galaxia","swarm-rooms"):
            plugins[name]=Client(str((bin_dir/name).resolve()),host)
            plugins[name].call("initialize",configPath=str(tmp/"config.json"),desktop=name=="swarm-rooms")
            plugins[name].call("activate")
        st, ga, rooms = plugins.values()
        st.command("stella_set_brain",brainModel="fixture")
        s=st.command("stella_add_memory",tag="test",content="saved by Stella")
        assert ga.call("service",service="collaboration.snapshot")["memories"]==s["memories"]
        r=rooms.command("galaxia_create_room",title="shared room",members=["demo"],projectDir=str(tmp))
        assert st.command("stella_load_state")["swarm_rooms"]==r["swarm_rooms"]
        rid=r["swarm_rooms"][0]["id"]
        rooms.command("galaxia_post_message",roomId=rid,content="@demo check progress")
        deadline=time.monotonic()+6
        while time.monotonic()<deadline:
            delta=[e["payload"]["accumulated"] for e in rooms.events if e["event"]=="galaxia-delta" and e["payload"]["room_id"]==rid]
            if "worker completed" in delta: break
            time.sleep(.02)
        assert delta[:2]==["worker","worker completed"],delta
        assert "not room content" not in delta
        assert "saved by Stella" in st.command("stella_read_docs")["memory_md"]
        assert st.call("service",service="memory.recall",params={"query":"saved by Stella"})["matches"][0]["tag"]=="test"
        st.call("service",service="memory.document",params={"markdown":"Mirage provided this memory document"})
        def memory(action, **args): return st.call("service",service="memory.manage",params={"action":action,**args})
        def recall(query): return st.call("service",service="memory.recall",params={"query":query})["matches"]
        mid=memory("add",tag="test",content="runtime-probe memory")["id"]
        assert recall("runtime-probe")[0]["id"]==mid
        memory("delete",id=mid)
        assert not recall("runtime-probe")
        memory("add",tag="test",content="for clearing")
        memory("clear"); assert not recall("for clearing")
        st.call("service",service="memory.document",params={"markdown":"Mirage provided this memory document"})
        assert st.command("stella_read_docs")["memory_md"]=="Mirage provided this memory document"
        answer=st.command("stella_ask_brain",message="inspect",mode="work")["message"]
        assert answer["content"]=="found abc" and answer["tool_traces"][-1]["name"]=="inspect"
        applied=st.command("stella_dispatch_plan",messageId=answer["id"],plan=answer["plan"])
        assert applied["missions"][0]["status"]=="completed"
        assert any(r["title"]=="planned room" for r in rooms.call("service",service="collaboration.snapshot")["swarm_rooms"])
        projected=st.call("service",service="collaboration.snapshot",params={"fields":["brain_model"]})
        assert projected=={"brain_model":"fixture"},projected
        run=ga.call("tool",name="galaxia_disperse",context={"cwd":str(tmp),"sessionId":"abc","agent":"demo"},arguments={"tasks":[{"agent":"demo","task":"check the area"}]})
        assert run["results"][0]["status"]=="done",run
        assert any(room.get("hive",{}).get("steps") for room in st.call("service",service="collaboration.snapshot")["swarm_rooms"] if room.get("hive"))
        pos=len(seen)
        assert st.command("stella_ask_brain",message="hi",mode="chat")["message"]["content"]=="just a chat"
        assert not any(m.startswith("tools.") for m,_ in seen[pos:])
        with futures.ThreadPoolExecutor() as pool:
            one=pool.submit(st.command,"stella_update_profile",name="Stella persisted")
            two=pool.submit(rooms.command,"galaxia_set_goal",roomId=r["swarm_rooms"][0]["id"],goal="persisted too")
            one.result(); two.result()
        snapshot=ga.call("service",service="collaboration.snapshot")
        assert snapshot["chief_name"]=="Stella persisted" and any(r["goal"]=="persisted too" for r in snapshot["swarm_rooms"])
        st.close()
        st = plugins["stella"]=Client(str((bin_dir/"stella").resolve()),host)
        st.call("initialize",configPath=str(tmp/"config.json"),desktop=False)
        st.call("activate")
        assert st.call("service",service="collaboration.snapshot")==snapshot
        print("PASS: actual Stella/Galaxia/Swarm Rooms binaries; shared disk, concurrent updates, restart, profile docs, work/chat tool turns, planned room via plugin service. Galaxia worker dispatch with persisted results; room forwards live content and excludes thinking. No live provider.")
    finally:
        for c in reversed(list(plugins.values())): c.close()

def check_staged_initialization(bin_dir,tmp):
    data={"swarm_rooms":[{"id":"active","hive":{"status":"running","steps":[{"status":"working"}]},"members":[{"status":"working"}]},{"id":"chat","members":[{"status":"working"}]}],"schedules":[{"id":"job","last_status":"运行中"}]}
    state=tmp/"nexus_state.json"
    state.write_text(json.dumps(data))
    legacy=json.loads(state.read_text())
    legacy.update(chief_name="Nexus",chief_avatar="assets/gijinka/agy.png",stella_avatar_migrated=False)
    legacy["swarm_rooms"][1]["members"][0]["avatar"]="assets/gijinka/codex.png"
    state.write_text(json.dumps(legacy))
    original=state.read_bytes()
    clients=[]
    try:
        for name in ("galaxia","swarm-rooms","stella"):
            c=Client(str((bin_dir/name).resolve()),lambda m,p:None)
            clients.append(c)
            c.call("initialize",configPath=str(tmp/"config.json"),desktop=True)
            assert state.read_bytes()==original, "a staged upgrade changed live state"
            assert not (tmp/"orchestrator").exists(), "a staged upgrade modified live profile documents"
        for c in clients:
            c.call("activate")
            c.call("activate")
        result=json.loads(state.read_text())
        assert result["chief_name"]=="Stella" and result["chief_avatar"]=="assets/gijinka/stella.webp"
        assert result["swarm_rooms"][1]["members"][0]["avatar"]=="assets/gijinka/codex.webp"
        assert result["swarm_rooms"][0]["hive"]["steps"][0]["status"]=="interrupted"
        assert result["swarm_rooms"][1]["members"][0]["status"]=="waiting"
        assert result["schedules"][0]["last_status"]!="运行中"
        print("PASS: staging all three packages leaves old running state untouched; activation recovers interrupted work once")
    finally:
        for c in clients:c.close()

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as d:
        test(Path(sys.argv[1]),Path(d))
    with tempfile.TemporaryDirectory() as d:
        check_staged_initialization(Path(sys.argv[1]),Path(d))

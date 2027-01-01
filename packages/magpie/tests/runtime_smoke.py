"""Real Magpie package process and loopback gateway; never contacts a provider.

Usage: python packages/magpie/tests/runtime_smoke.py <path to astrism-magpie>
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json, os, sys, tempfile, threading
from pathlib import Path
from urllib.request import Request, urlopen
sys.path.insert(0,str(Path(__file__).resolve().parents[2]/"collaboration"/"tests"))
from runtime_smoke import Client

def run(binary,tmp):
    seen, limited = [], [True]
    class Fixture(BaseHTTPRequestHandler):
        def log_message(self,*_): pass
        def do_GET(self):
            seen.append((self.path,self.headers.get("Authorization")))
            data={
                "/v1/models":{"data":[{"id":"m"}]},
                "/v1/magpie/limit":{"limit":{"period":"day","tokenLimit":100,"tokens":25}} if limited[0] else {"full":True},
                "/v1/magpie/quotas":[{"provider":"demo","user":"fixture","remaining_pct":40}],
                "/v1/magpie/accounts":[],
                "/v1/magpie/quotas/history":[{"provider":"demo","user":"fixture","left":32}],
                "/v1/magpie/usage":{"calls":1}
            }[self.path]
            body=json.dumps(data).encode()
            self.send_response(200);self.send_header("Content-Length",str(len(body)));self.send_header("Content-Type","application/json");self.end_headers();self.wfile.write(body)
    http=ThreadingHTTPServer(("127.0.0.1",0),Fixture)
    threading.Thread(target=http.serve_forever,daemon=True).start()
    url="http://127.0.0.1:"+str(http.server_port)
    callbacks=[]
    def host(method,p):
        callbacks.append(method)
        if method=="agent.list":return [{"agent_type":"dynamic-key","name":"Dynamic","enabled":True,"capabilities":{"magpie_id":"dynamic-tool"}}]
        if method=="gateway.models":
            headers={"Authorization":"Bearer "+p["token"]} if p.get("token") else {}
            with urlopen(Request(p["url"]+"/models",headers=headers),timeout=3) as f:return json.load(f)["data"]
        raise AssertionError(method)
    client=Client(binary,host)
    try:
        library=tmp/"library.json"; library.write_text(json.dumps({"skills":[{"name":"existing","agents":["external-only"]}]}))
        cli=tmp/"magpie-fixture"
        # The optional action fixture on UNIX is an executable argument recorder.
        if os.name!="nt":
            from shlex import quote
            cli.write_text("#!/bin/sh\nprintf '%s\\n' \"$@\" >> "+quote(str(tmp/"cli.log"))+"\n");cli.chmod(0o700)
        client.call("initialize",settings={"url":url,"token":"fixture-only","configDir":str(tmp),"cliPath":str(cli)},desktop=False)
        assert not callbacks and not seen
        client.call("activate")
        assert client.call("gateway.endpoint")["url"]==url+"/v1"
        assert client.command("quotas")["lowest_remaining_pct"]==75 and [p for p,_ in seen]==["/v1/magpie/limit"]
        limited[0]=False
        assert client.command("quotas")["lowest_remaining_pct"]==40
        assert set(p for p,_ in seen)=={"/v1/magpie/"+s for s in ["limit","quotas","quotas/history","accounts","usage"]}
        assert client.command("history")["rows"][0]["left_pct"]==32
        assert client.command("models")==[{"id":"m"}]
        assert all(auth=="Bearer fixture-only" for _,auth in seen)
        assert client.command("test",url=url.replace("127.0.0.1","localhost"))==[{"id":"m"}] and seen[-1][1] is None,"stale credential after endpoint change"
        assert client.command("libraryOverview")["skills"][0]["other_agent_count"]==1
        assert client.call("service",service="library.registerSkill",params={"name":"fixture","markdown":"# Fixture"})
        assert (tmp/"library"/"skills"/"fixture"/"SKILL.md").read_text()=="# Fixture"
        assert json.loads(library.read_text())["skills"][-1]["agents"]==["dynamic-tool"]
        if os.name!="nt":
            assert client.command("libraryAction",action="set_skill_agents",name="existing",agents=["dynamic-tool"])["ok"]
            log=(tmp/"cli.log").read_text()
            assert "external-only,dynamic-tool" in log
        print("PASS: cold initialize, capped/full quotas, usage/history, private route, draft origin token isolation, dynamic agent catalog, real library writes and CLI actions")
    finally:
        client.close();http.shutdown();http.server_close()
if __name__=="__main__":
    with tempfile.TemporaryDirectory() as d:run(Path(sys.argv[1]).resolve(),Path(d))

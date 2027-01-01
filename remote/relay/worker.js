// Astrism's optional self-hosted relay. It knows routing IDs, not pairing
// secrets or the contents of any authenticated application frame.
export default {
 async fetch(request,env){
   const url=new URL(request.url);
   const m=url.pathname.match(/^\/v1\/([a-f0-9]{64})\/(host|peer)$/);
   if(m){
     if(request.headers.get("Upgrade")?.toLowerCase()!=="websocket")return new Response("WebSocket required",{status:426});
     if(m[2]==="host"){
       if(!env.RELAY_HOST_KEY)return new Response("Configure RELAY_HOST_KEY",{status:503});
       if(request.headers.get("Authorization")!=="Bearer "+env.RELAY_HOST_KEY)return new Response("Invalid host key",{status:401});
     }
     const stub=env.ROOMS.get(env.ROOMS.idFromName(m[1]));
     return stub.fetch(new Request("https://relay.internal/"+m[2],{headers:{Upgrade:"websocket"}}));
   }
   if(url.pathname.startsWith("/v1/"))return new Response("Unknown route",{status:404});
   const asset=await env.ASSETS.fetch(request);const headers=new Headers(asset.headers);
   headers.set("Content-Security-Policy","default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self' wss:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'");
   headers.set("Referrer-Policy","no-referrer");headers.set("X-Content-Type-Options","nosniff");
   headers.set("Cache-Control","no-cache");
   return new Response(asset.body,{status:asset.status,headers});
 }
};
export class RelayRoom {
 constructor(state){this.state=state;}
 host(){return this.state.getWebSockets("host").find(ws=>ws.readyState===1);}
 peers(){return this.state.getWebSockets("peer");}
 send(ws,packet){try{ws.send(JSON.stringify(packet));}catch{try{ws.close(1011,"Disconnected");}catch{}}}
 closePeers(){for(const p of this.peers()){try{p.close(1012,"Host reconnecting");}catch{}}}
 async fetch(request){
   const role=new URL(request.url).pathname;
   if(role==="/peer"&&!this.host())return new Response("Desktop offline",{status:503});
   const pair=new WebSocketPair();const [client,server]=Object.values(pair);
   if(role==="/host"){
     this.closePeers();
     for(const old of this.state.getWebSockets("host")){try{old.close(1012,"Host reconnected");}catch{}}
     this.state.acceptWebSocket(server,["host"]);server.serializeAttachment({role:"host"});
   }else if(role==="/peer"){
     const peer=crypto.randomUUID();this.state.acceptWebSocket(server,["peer","peer:"+peer]);
     server.serializeAttachment({role:"peer",peer});
   }else{return new Response("Unknown endpoint",{status:404});}
   return new Response(null,{status:101,webSocket:client});
 }
 webSocketMessage(ws,message){
   if(typeof message!=="string")return;
   let packet;try{packet=JSON.parse(message);}catch{return;}
   const meta=ws.deserializeAttachment();
   if(meta?.role==="host"){
     const peer=typeof packet.peer==="string"?this.state.getWebSockets("peer:"+packet.peer)[0]:null;
     if(!peer)return;
     if(packet.type==="close"){try{peer.close(1008,"Pairing authentication failed");}catch{}return;}
     if(packet.data!==undefined)this.send(peer,packet.data);
   }else if(meta?.role==="peer"){
     const host=this.host();
     if(!host){try{ws.close(1012,"Desktop offline");}catch{}return;}
     this.send(host,{peer:meta.peer,data:packet});
   }
 }
 webSocketClose(ws){
   const meta=ws.deserializeAttachment();
   if(meta?.role==="host"){
     if(!this.state.getWebSockets("host").some(x=>x!==ws&&x.readyState===1))this.closePeers();
   }else if(meta?.role==="peer"){const host=this.host();if(host)this.send(host,{peer:meta.peer,type:"left"});}
 }
 webSocketError(ws){this.webSocketClose(ws);}
}

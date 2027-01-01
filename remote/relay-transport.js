// Shared mobile transport for the optional self-hosted relay. The pairing
// secret remains in the URL fragment/session memory and is never sent to it.
const enc=new TextEncoder(), dec=new TextDecoder();
const domain=enc.encode("astrism-relay/v1");
function concat(...xs){const x=new Uint8Array(xs.reduce((n,v)=>n+v.length,0));let at=0;for(const v of xs){x.set(v,at);at+=v.length;}return x;}
function b64(bytes){let s="";for(let i=0;i<bytes.length;i+=0x8000)s+=String.fromCharCode(...bytes.subarray(i,i+0x8000));return btoa(s).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/,"");}
function unb64(s){const raw=atob(s.replace(/-/g,"+").replace(/_/g,"/"));return Uint8Array.from(raw,c=>c.charCodeAt(0));}
const hex=x=>Array.from(x,b=>b.toString(16).padStart(2,"0")).join("");
function nonce(n){const iv=new Uint8Array(12);new DataView(iv.buffer).setBigUint64(4,n);return iv;}
async function derive(secret,client,host,direction){
 const material=await crypto.subtle.importKey("raw",secret,"HKDF",false,["deriveKey"]);
 return crypto.subtle.deriveKey({name:"HKDF",hash:"SHA-256",salt:concat(client,host),info:concat(domain,enc.encode(direction))},material,{name:"AES-GCM",length:256},false,["encrypt","decrypt"]);
}
export class RelayClient {
 constructor(key,receive,origin=location.origin){
   this.key=key;this.receive=receive;this.origin=origin;this.pending=new Map();this.socket=null;this.ready=false;this.next=0;
 }
 async open(){
   if(this.ready&&this.socket?.readyState===WebSocket.OPEN)return;
   if(this.opening)return this.opening;
   this.opening=this.establish().finally(()=>{this.opening=null;});
   return this.opening;
 }
 async establish(){
   if(!crypto.subtle)throw Error("Encrypted relay requires HTTPS");
   const secret=unb64(this.key);
   if(secret.length!==32)throw Error("Invalid relay pairing link");
   const route=hex(new Uint8Array(await crypto.subtle.digest("SHA-256",concat(domain,enc.encode("/route"),secret))));
   const url=new URL("/v1/"+route+"/peer",this.origin);url.protocol=url.protocol==="https:"?"wss:":"ws:";
   const client=crypto.getRandomValues(new Uint8Array(32));let tx,rx,send=0n,recv=0n;
   let incoming=Promise.resolve(),outgoing=Promise.resolve(),resolveOpen,rejectOpen;
   const ready=new Promise((r,j)=>{resolveOpen=r;rejectOpen=j;});
   const ws=new WebSocket(url);this.socket=ws;this.ready=false;
   let timer=setTimeout(()=>{rejectOpen(Error("Relay handshake timed out"));ws.close();},15000);
   this.seal=value=>{
     const task=outgoing.then(async()=>{
       if(this.socket!==ws||ws.readyState!==WebSocket.OPEN||!tx)throw Error("Relay disconnected");
       const n=send++;const cipher=await crypto.subtle.encrypt({name:"AES-GCM",iv:nonce(n),additionalData:domain,tagLength:128},tx,enc.encode(JSON.stringify(value)));
       ws.send(JSON.stringify({n:n.toString(),ciphertext:b64(new Uint8Array(cipher))}));
     });
     outgoing=task.catch(()=>{});return task;
   };
   ws.onopen=()=>ws.send(JSON.stringify({type:"hello",nonce:b64(client)}));
   ws.onmessage=e=>{incoming=incoming.then(async()=>{
     if(this.socket!==ws)return;
     const frame=JSON.parse(e.data);
     if(frame.type==="hello"&&!rx){
       const host=unb64(frame.nonce);if(host.length!==32)throw Error("Invalid host handshake");
       [tx,rx]=await Promise.all([derive(secret,client,host,"/phone"),derive(secret,client,host,"/host")]);return;
     }
     if(!rx||BigInt(frame.n)!==recv)throw Error("Out of sequence relay frame");
     const plain=await crypto.subtle.decrypt({name:"AES-GCM",iv:nonce(recv),additionalData:domain,tagLength:128},rx,unb64(frame.ciphertext));
     recv++;
     const v=JSON.parse(dec.decode(plain));
     if(v.type==="ready"&&!this.ready){await this.seal({type:"ready"});this.ready=true;clearTimeout(timer);resolveOpen();}
     else if(v.type==="response"){
       const p=this.pending.get(v.id);if(!p)return;this.pending.delete(v.id);
       if(v.status>=200&&v.status<300)p.resolve(v.body);else p.reject(Error(v.body?.error||"Remote request failed"));
     }else if(v.type==="event")this.receive(v.value);
   }).catch(err=>{rejectOpen(err);ws.close();});};
   ws.onerror=()=>{rejectOpen(Error("Relay unavailable"));ws.close();};
   this.closed=new Promise(r=>{ws.onclose=()=>{
     clearTimeout(timer);
     if(this.socket===ws){this.ready=false;for(const p of this.pending.values())p.reject(Error("连接已断开；操作状态可能未知，请先查看会话"));this.pending.clear();}
     rejectOpen(Error("Relay disconnected"));r();
   };});
   return ready;
 }
 async rpc(path,body){
   await this.open();
   const id=String(++this.next);
   const promise=new Promise((resolve,reject)=>this.pending.set(id,{resolve,reject}));
   this.seal({type:"rpc",id,path,method:body===undefined?"GET":"POST",body:body??null}).catch(e=>{const p=this.pending.get(id);this.pending.delete(id);p?.reject(e);});
   return promise;
 }
 close(){this.socket?.close();this.ready=false;}
}

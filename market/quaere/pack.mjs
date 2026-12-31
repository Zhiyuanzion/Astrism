import {readFile,writeFile} from "node:fs/promises";
const files={};
for(const name of ["index.mjs","data.mjs","ui.mjs","experiments.mjs","analyze.mjs","literature.mjs","style.css"])
  files[name]=await readFile(new URL(name,import.meta.url),"utf8");
const pkg={id:"quaere",apiVersion:2,version:"0.1.0",name:"Quaere",description:"项目级科研工作台：实验记录、IRIS Analyze、文件式文献库与证据逻辑图。",author:"Astrism",category:"科研",icon:"compass",permissions:["projects"],entry:"index.mjs",style:"style.css",files};
await writeFile(new URL("package-v2.json",import.meta.url),JSON.stringify(pkg,null,2)+"\n");

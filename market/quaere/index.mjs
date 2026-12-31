import {recordRun} from "./data.mjs";
import {mountExperiments} from "./experiments.mjs";
import {mountAnalyze} from "./analyze.mjs";
import {mountLiterature} from "./literature.mjs";

export function activate(ctx) {
  ctx.projects.registerProfile({
    id:"quaere",name:"Quaere",modeColor:{light:"#08746b",dark:"#70d9cf"},hide:["worktree","ide"],terminalKinds:["run","debug"],
    panes:[
      {id:"experiments",label:"Lumen",mount:mountExperiments},
      {id:"analyze",label:"IRIS Analyze",mount:mountAnalyze},
      {id:"literature",label:"文献库",mount:mountLiterature},
    ],
    onRun:recordRun,
  });
  return {};
}

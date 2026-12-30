// Rebuild the pinned local bundle with npm ci --ignore-scripts && npm run build.
import {build} from "esbuild";
import {readFile, writeFile, readdir} from "node:fs/promises";

const output="../../src/assets/vendor/codemirror";
const {metafile}=await build({
  stdin:{resolveDir:process.cwd(),contents:`
    export {EditorState} from "@codemirror/state";
    export {EditorView,lineNumbers,highlightActiveLineGutter,highlightSpecialChars,drawSelection,
      dropCursor,rectangularSelection,highlightActiveLine} from "@codemirror/view";
    export {keymap} from "@codemirror/view";
    export {history,historyKeymap,defaultKeymap,indentWithTab} from "@codemirror/commands";
    export {foldGutter,foldKeymap,indentOnInput,bracketMatching,syntaxHighlighting} from "@codemirror/language";
    export {search,searchKeymap,openSearchPanel,highlightSelectionMatches,gotoLine} from "@codemirror/search";
    export {completionKeymap,closeBrackets,closeBracketsKeymap,autocompletion} from "@codemirror/autocomplete";
    export {classHighlighter} from "@lezer/highlight";
    ${["javascript","python","rust","go","cpp","html","css","json","yaml","markdown"]
      .map(name=>'export {'+name+'} from "@codemirror/lang-'+name+'";').join("\n")}
  `},
  bundle:true,format:"esm",minify:true,legalComments:"none",metafile:true,
  supported:{"template-literal":false},outfile:output+"/editor.js",
  banner:{js:"// CodeMirror and dependencies. See LICENSES.txt and tools/editor/build.mjs."},
});

const dirs=new Set();
for(const filename of Object.keys(metafile.inputs)){
  const dir=filename.match(/^.*node_modules\/(?:@[^/]+\/)?[^/]+/)?.[0];
  if(dir)dirs.add(dir);
}
const notices=[];
for (const dir of [...dirs].sort()) {
  const {name,version}=JSON.parse(await readFile(dir+"/package.json","utf8"));
  const license=(await readdir(dir)).find(file=>/^licen[sc]e(?:\.md|\.txt)?$/i.test(file));
  if (!license) throw new Error("Missing license for "+name);
  const text=await readFile(dir+"/"+license,"utf8");
  notices.push(name+" "+version+"\n"+text.trim().replace(/[ \t]+$/gm,""));
}
await writeFile(output+"/LICENSES.txt",notices.join("\n\n")+"\n");

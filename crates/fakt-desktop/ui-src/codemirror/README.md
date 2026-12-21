# XML editor bundle

`editor.js` here is the source of `ui/vendor/codemirror/editor.js`: CodeMirror 6 (MIT) with XML
highlighting, element folding, line numbers and the finding marks on the line numbers. Rebuild it with

```
npm install
npx esbuild editor.js --bundle --minify --format=iife --global-name=FaktCM --target=es2019 --outfile=../../ui/vendor/codemirror/editor.js
```

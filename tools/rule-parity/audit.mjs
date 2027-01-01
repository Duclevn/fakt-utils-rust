/** Run from the workspace root with Node 24+ and the JDK 25 used for the Java app.
 * Default verifies pins. --record explicitly saves fresh observations, including mismatches.
 */
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {zstdDecompressSync} from 'node:zlib';
import assert from 'node:assert/strict';
import {cargo as findCargo, parse} from '../upstream/upstream.mjs';
import { javaApp, javaCli } from '../java-app.mjs';

const java = javaApp;
// Java tells on stderr that it saw this, among the answers.
delete process.env.JAVA_TOOL_OPTIONS;
const repo = process.env.PARITY_M2 || os.homedir().replaceAll('\\','/') + '/.m2/repository';
const root = 'tools/rule-parity/', work = 'target/rule-parity/';
const cargoExe = findCargo(), bin = path.dirname(cargoExe);
// `tools/upstream/upstream.mjs verify` gives the jars it built.
const cli = javaCli();
const desktop = process.env.PARITY_DESKTOP || java + '/facturx-desktop/target/fakt-utils-2.5.5.jar';
const rules = 'port-java-to-rust/helger-phive-rules/';
const read = p => fs.readFileSync(p,'utf8').replace(/^\uFEFF/,'').replaceAll('\r\n','\n');
const sha = b => createHash('sha256').update(b).digest('hex');
const lines = s => s.split('\n').filter(Boolean).map(x=>x.split('\t'));
const pack = a => a.map(x=>x.join('\t').replace(/\t+$/,'')).join('\n')+'\n';
const clean = p => p.replace(/^\//,'');
const record = process.argv.includes('--record');
const onlyFiles = process.argv.includes('--files');
const check = (file,data,folder=root) => {
    fs.writeFileSync(work+file,data);
    if (record) fs.writeFileSync(folder+file,data);
    if (read(folder+file)!==data) {
        console.error('Pin changed. Compare '+folder+file+' with '+work+file);
        process.exitCode=1;
    }
};
fs.mkdirSync(work,{recursive:true});
function run(cmd,args,log) {
    const r=spawnSync(cmd,args,{encoding:'utf8',maxBuffer:64*1024*1024});
    if (log) fs.writeFileSync(work+log,r.stderr);
    if (r.error) throw r.error;
    if (r.status!==0) throw Error(r.stderr+r.stdout);
    return r.stdout.replaceAll('\r\n','\n');
}
const ex = ['jaxp.validation','impl.xs','xni.grammars','xs'].map(s=>'--add-exports=java.xml/com.sun.org.apache.xerces.internal.'+s+'=ALL-UNNAMED');
const jdk = process.env.JAVA_HOME+'/bin/';
run(jdk+'javac',['-proc:none',...ex,'-cp',cli,'-d',work,root+'Probe.java']);
const day0=parse(read('port-java-to-rust/UPSTREAM.toml'))['java-app'].day;
function probe(jar,args,log) {
    return run(jdk+'java',['-Xmx768m','-XX:ActiveProcessorCount=1','-Dpeppolutils.referenceDate='+day0,...ex,'-cp',work+path.delimiter+jar,'Probe',...args],log);
}
// What the XML parser takes. crates/fakt-core/tests/xml_parity.rs holds Rust against it.
run(jdk+'java',['--add-opens=java.xml/com.sun.org.apache.xerces.internal.util=ALL-UNNAMED','-cp',cli,root+'Parsing.java',work,root+'encodings.tsv']);
for (const f of ['parsing.tsv','encodings.tsv']) check(f,read(work+f));
// Schema validation (crates/fakt-xsd), XPath (crates/fakt-xpath), the values JAXB reads, and the conversions.
const small=['-XX:ActiveProcessorCount=1','-cp',cli], data='crates/fakt-core/tests/data/';
run(jdk+'java',[...small,root+'Schemas.java',work]);
for (const f of ['datatypes.tsv','schemas.tsv']) check(f,read(work+f));
run(jdk+'java',[...small,root+'Expressions.java',work]);
check('expressions.tsv',read(work+'expressions.tsv'));
run(jdk+'java',[...small,root+'Values.java',work]);
check('values.tsv',read(work+'values.tsv'),'port-java-to-rust/helger-phlox/tests/');
check('dates.tsv',read(work+'dates.tsv'),'port-java-to-rust/java-compat/tests/');
run(jdk+'java',[...small,root+'Conversions.java',data,work+'conversions.tsv']);
check('conversions.tsv',read(work+'conversions.tsv'),data);
// PDF/A (port-java-to-rust/verapdf), and the whole validation of the same PDFs before and after the rules of 2027.
const pdfs=work+'pdfs', vera='port-java-to-rust/verapdf/';
fs.rmSync(pdfs,{recursive:true,force:true});
run(cargoExe,['run','--quiet','--package','verapdf','--example','unpack','--',pdfs]);
check('cases.tsv',run(jdk+'java',['-Dstdout.encoding=UTF-8',...small,vera+'tools/PdfA.java',pdfs]),vera+'tests/');
check('cases-3a.tsv',run(jdk+'java',['-Dstdout.encoding=UTF-8',...small,vera+'tools/PdfA.java','as=3a',pdfs]),vera+'tests/');
for (const day of ['2026-12-25','2027-01-04']) {
    const f='pdf-verdicts-'+day+'.tsv';
    run(jdk+'java',['-Dpeppolutils.referenceDate='+day,...small,root+'Verdicts.java',pdfs,work+f]);
    check(f,read(work+f).replaceAll(path.normalize(pdfs)+path.sep,'FOLDER/'),data);
}
// Which of them take an edited invoice; those that differ in their XMP only are left out.
const few=work+'few', edit=work+'edit.xml';
fs.rmSync(few,{recursive:true,force:true});
fs.mkdirSync(few);
for (const f of fs.readdirSync(pdfs)) if (!f.startsWith('x_')) fs.copyFileSync(pdfs+'/'+f,few+'/'+f);
fs.writeFileSync(edit,fs.readFileSync('tools/feature-parity/base.xml','utf8').replaceAll('INV-2026-0042','EDIT-542'));
run(jdk+'java',['-Dpeppolutils.referenceDate=2026-12-25',...small,root+'Saves.java',few,edit,work+'saved',work+'pdf-saves.tsv']);
check('pdf-saves.tsv',read(work+'pdf-saves.tsv'),data);
const scan=lines(probe(cli,['scan',cli,desktop,repo]));
const poms = ['pom.xml','facturx-core/pom.xml','facturx-cli/pom.xml','facturx-desktop/pom.xml'];
check('versions.tsv',pack([...poms.map(p=>[p,sha(read(java+'/'+p))]),...scan.filter(a=>a[0]==='gav').sort()]));
const jars=new Map(), rust=new Map(), used=new Set(), registry=new Map(), refs=new Map();
for (const [tag,a,b,c,d,e,f] of scan) {
    if(tag==='file') {
        if(!jars.has(b)) jars.set(b,new Map());
        jars.get(b).set(a,c);
    } else if(tag==='ref') {
        if(!refs.has(a)) refs.set(a,new Set());
        refs.get(a).add(path.posix.join(path.posix.dirname(a),b));
    } else if(tag==='exec') {
        if(!registry.has(a)) registry.set(a,[]);
        // Java hands over the schema of XML signatures too, which no schema of KSeF names.
        registry.get(a).push([b,c,d,e,a.startsWith('pl.ksef:')?f.replace('|schemas/xmldsig-core-schema.xsd',''):f]);
        used.add(clean(d));
        if(d.endsWith('.xsd')) for(const file of f.split('|')) if(file.endsWith('.xsd')) used.add(file);
    }
}
for (const p of used) for (const file of refs.get(p)||[]) used.add(file);
for (const [tag,p] of scan) if(tag==='include') assert(!used.has(p),p);
const source=read(rules+'src/generated.rs');
const files=[...source.matchAll(/FileEntry \{ path: "([^"]+)", frame: (\d+), offset: (\d+), len: (\d+) \}/g)];
const frames=new Map();
for (const [,p,n,o,l] of files) {
    if(!frames.has(n)) frames.set(n,zstdDecompressSync(fs.readFileSync(rules+'data/frames/'+n.padStart(3,'0')+'.zst')));
    const bytes=frames.get(n).subarray(+o,+o + +l);
    assert.equal(bytes.length,+l);
    assert(!rust.has(p));
    rust.set(p,bytes);
}
for (const f of ['syntaxes.xml','value-providers.xml']) {
    used.add('ddd/'+f);
    rust.set('ddd/'+f,fs.readFileSync('port-java-to-rust/helger-ddd/data/'+f));
}
const inventory=[['scope','path','Maven jar','Maven SHA256','CLI','desktop','Rust raw','Rust text']];
const names=[...new Set([...used,...rust.keys(),...jars.keys()])].sort();
for (const p of names) {
    const map=jars.get(p)||new Map();
    const deps=[...map].filter(([a])=>!a.startsWith('fakt-utils'));
    if (!used.has(p) && !rust.has(p) && !deps.some(([j])=>j.startsWith('phive-rules-')) && !p.endsWith('.sch')) continue;
    const bytes=rust.get(p);
    const text=bytes?.toString('utf8').replace(/^\uFEFF/,'');
    const scope=used.has(p)?'used':rust.has(p)?'rust-only':'outside VES';
    if(!deps.length) deps.push(['-','-']);
    for (const [jar,h] of deps) {
        const status = hash=>!hash?'-':h===hash?'=':hash;
        const ddd=p.startsWith('ddd/');
        const normalized=ddd?text?.replaceAll('\r\n','\n'):text;
        inventory.push([scope,p,jar,h,status(map.get(path.basename(cli))),status(map.get(path.basename(desktop))),
            ddd && sha(normalized)===h?'= after LF':status(bytes&&sha(bytes)),status(bytes&&sha(normalized))]);
        if(scope!=='outside VES' && (!bytes || h!==sha(ddd?normalized:bytes) || h!==map.get(path.basename(cli)))) process.exitCode=1;
    }
}
for (const f of ['peppol-identifiers-v1.xsd','peppol-smp-types-v1-ext.xsd','ws-addr.xsd','xmldsig-core-schema.xsd']) {
    const p=(f.startsWith('peppol')?'external/schemas/':'schemas/')+f;
    const map=jars.get(p);
    const [jar,h]=[...map].find(([a])=>!a.startsWith('fakt-utils'));
    const raw=fs.readFileSync('port-java-to-rust/helger-peppol/schemas/'+f);
    const lf=sha(raw.toString().replaceAll('\r\n','\n'));
    const status=x=>x===h?'=':x;
    inventory.push(['SMP',p,jar,h,status(map.get(path.basename(cli))),status(map.get(path.basename(desktop))),
        lf===h?'= after LF':sha(raw),status(lf)]);
}
check('files.tsv',pack(inventory));
const counts=arr=>Object.fromEntries(Object.entries(Object.groupBy(arr,x=>x)).map(([k,v])=>[k,v.length]));
console.log('Files',counts(inventory.slice(1).map(([s,p,j,h,c,d,r,t])=>[s,path.extname(p),...[c,d,r,t].map(x=>x.length===64?'diff':x)].join(' '))));
if(process.argv.includes('--hashes')) process.exit(process.exitCode||0);
const rs=new Map();
let id,date,dep;
for(const line of source.split('\n')) {
    if(line.includes('VesDef { group:')) {
        const [,g,a,v,deprecated,y,m,d]=line.match(/group: "(.*?)", artifact: "(.*?)", version: "(.*?)".*deprecated: (\w+), valid_from: (?:Some\(\((\d+), (\d+), (\d+)\)\)|None)/);
        id=[g,a,v].join(':');
        dep=deprecated;
        date=y?[y,m.padStart(2,'0'),d.padStart(2,'0')].join('-'):'null';
        rs.set(id,[]);
    } else if(line.includes('Executor::')) {
        const p=line.match(/resource: "(.*?)"/)[1], xsd=line.includes('Executor::Xsd');
        const meta=xsd?line.match(/files: &\[(.*?)\]/)[1].split(', ').map(i=>files[i][1]):
            [...line.matchAll(/\("([^"]+)", Level::(\w+)\)/g)].map(([,k,v])=>k+'='+v.toLowerCase());
        const cond=line.match(/xpath: "(.*?)", namespaces:/);
        if(cond) {
            const partial=line.includes('Executor::Partial');
            meta.push((partial?'partial=':'if=')+cond[1]);
            for(const [,k,v] of line.matchAll(/\("([^"]+)", "([^"]+)"\)/g)) meta.push((partial?'partial-ns:':'ns:')+k+'='+v);
        }
        rs.get(id).push([date,dep,p,String(xsd),meta.sort().join('|')]);
    }
}
const steps=[['VESID','step','validFrom','deprecated','Java resource','stopOnError','Java XSD sources / levels / conditions','Rust (= or actual)']];
for(const id of [...new Set([...registry.keys(),...rs.keys()])].sort()) {
    const j=registry.get(id)||[],r=rs.get(id)||[];
    for(let i=0;i<Math.max(j.length,r.length);i++) {
        const same=JSON.stringify(j[i])===JSON.stringify(r[i]);
        steps.push([id,i+1,...(j[i]||['-','-','-','-','-']),same?'=':JSON.stringify(r[i]||null)]);
        if(!same) process.exitCode=1;
    }
}
check('registry.tsv',pack(steps));
console.log('VES',registry.size,rs.size,'steps',counts(steps.slice(1).map(a=>a.at(-1)==='='?'equal':a[6].includes('partial=')?'partial':'different')));
if (!onlyFiles) {
    const cargo = args=>run(cargoExe,['--offline','test','-j','3','-p','fakt-core','--test','rule_parity_java',...args]);
    process.env.PATH=bin+path.delimiter+process.env.PATH;
    cargo(['export_inputs','--','--ignored']);
    const envelopes=probe(cli,['envelopes',work],'envelopes.log');
    for (const [id,,h] of lines(envelopes)) assert.equal(h,sha(fs.readFileSync(work+id+'.xml')));
    check('envelopes.tsv',envelopes);
    cargo(['envelope_verdicts']);
    const oracle=probe(cli,[work],'messages.tsv');
    check('java.tsv',oracle);
    const gui=probe(desktop,[work],'desktop-messages.tsv');
    check('desktop.tsv',gui);
    console.log('Desktop matches CLI:',gui===oracle);
    try { cargo(['java_verdicts']); } catch(err) {
        process.exitCode=1;
        if(!String(err).includes('differences')) throw err;
    }
    run(cargoExe,['--offline','test','-j','3','-p','fakt-core','--test','xml_parity']);
    const cases=lines(read(work+'cases.tsv'));
    const outputs=[...new Set(cases.map(x=>x[1]))].flatMap(day=>lines(read(work+'rust-'+day+'.tsv')));
    const results=new Map(outputs.map(([id,...row])=>[id,row]));
    assert.equal(results.size,cases.length);
    const differences=[['Java jar','case','Java valid','Rust valid','Java route','Rust route','only Java','only Rust']];
    const diff=(a,b)=>a.split(',').filter(x=>x!=='-'&&!b.split(',').includes(x)).join(',')||'-';
    for (const [jar,output] of [['CLI',oracle],['desktop',gui]]) {
        assert.equal(lines(output).length,cases.length);
        for (const [id,h,v,route,codes] of lines(output)) {
            const [rv,rr,rc]=results.get(id);
            assert.equal(h,sha(fs.readFileSync(work+id+'.xml')));
            if(v!==rv||route!==rr||codes!==rc) {
                differences.push([jar,id,v,rv,route,rr,diff(codes,rc),diff(rc,codes)]);
                if (jar==='CLI') process.exitCode=1;
            }
        }
    }
    check('differences.tsv',pack(differences));
    console.log('Cases',cases.length,'Java valid',lines(oracle).filter(a=>a[2]==='true').length,
        'CLI differences',differences.filter(a=>a[0]==='CLI').length,
        'desktop differences',differences.filter(a=>a[0]==='desktop').length,
        'direct envelope comparisons',lines(envelopes).length);
    coverage(oracle,results);
}

// Count distinct static IDs in literal SVRL output elements. A reused ID is counted
// once per VES. Only credit negative observations from the Java executor's actual file.
function coverage(oracle,results) {
    const ids=new Map();
    for (const file of used) if(file.endsWith('.xslt')) {
        const bytes=rust.get(file);
        assert.equal(sha(bytes),jars.get(file).get(path.basename(cli)));
        const xml=bytes.toString().replace(/<!--[\s\S]*?-->/g,'');
        const found=new Set();
        for(const m of xml.matchAll(/<svrl:(failed-assert|successful-report)\b([\s\S]*?)<\/svrl:\1>/g)) {
            const id=m[2].match(/<xsl:attribute\s+name="id"\s*>([^<]+)<\/xsl:attribute>/)?.[1]
                ?? m[2].split('>')[0].match(/\bid="([^"]+)"/)?.[1];
            if(id && !id.includes('{')) found.add(id.trim());
        }
        ids.set(file,found);
    }
    const stats=new Map();
    for(const [id,steps] of registry) {
        const files=steps.map(x=>clean(x[2])).filter(p=>p.endsWith('.xslt'));
        const all=new Set(files.flatMap(p=>[...ids.get(p)]));
        const available=steps.every(x=>jars.get(clean(x[2])).has(path.basename(desktop)));
        stats.set(id,{files,all,available,errors:new Set(),warnings:new Set(),matched:new Set(),runs:0});
    }
    const routes=new Map();
    for(const [key,,,route] of lines(oracle)) {
        const selected=new Set(route.split(',').filter(x=>/^(used|COMPLIANCE-VESID|FR-CTC-VESID)=/.test(x)).map(x=>x.split('=')[1]));
        routes.set(key,selected);
        for(const id of selected) stats.get(id).runs++;
    }
    for(const [key,path,code,level] of lines(read(work+'messages.tsv'))) {
        const file=clean(path);
        if(!file.endsWith('.xslt')||['invalid','valid'].includes(code)) continue;
        assert(ids.get(file).has(code),file+' '+code);
        const owner=[...routes.get(key)].filter(id=>stats.get(id).files.includes(file));
        assert.equal(owner.length,1,key+' '+code+' '+owner);
        const stat=stats.get(owner[0]);
        (level==='WARNING'?stat.warnings:stat.errors).add(code);
        const rust=results.get(key)[2].split(',');
        if(rust.some(x=>x.endsWith(':'+level+':'+code))) stat.matched.add(code);
    }
    const rows=[['VESID','desktop','selected','static IDs','Java error IDs','Java warning IDs','Rust observed same level','error IDs','warning IDs']];
    const list=s=>[...s].sort().join(',')||'-';
    for(const id of [...stats.keys()].sort()) {
        const s=stats.get(id);
        rows.push([id,s.available,s.runs,s.all.size,s.errors.size,s.warnings.size,s.matched.size,list(s.errors),list(s.warnings)]);
    }
    check('coverage.tsv',pack(rows));
}

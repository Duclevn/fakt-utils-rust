#!/usr/bin/env python3
import json,os,re,shutil,subprocess,sys,collections
# Usage: save_compare.py <fakt-utils binary> <SaveBatch dir (holds work/ and out/)> <file-list> [filter]
# Copies each PDF to <dir>/rwork, extracts and saves its XML with fakt-utils, and compares the save
# JSON and the validation of the saved PDF with what SaveBatch.java wrote for the Java CLI.
B=sys.argv[1]; O=sys.argv[2]
JW=O+'/work'; RW=O+'/rwork'
os.makedirs(RW,exist_ok=True)
only=sys.argv[4] if len(sys.argv)>4 else None
paths=[l.rstrip('\n') for l in open(sys.argv[3]) if l.strip()]
stats=collections.Counter(); ex=collections.defaultdict(list)
def run(args):
    r=subprocess.run([B]+args,capture_output=True,text=True,timeout=300)
    return (r.stdout or r.stderr).strip()
for p in paths:
    name=re.sub(r'^.*?/corpus/','',p).replace('/','__')
    if only and only not in name: continue
    jsave=O+'/out/'+name+'.save.json'
    if not os.path.exists(jsave): continue
    pdf=RW+'/'+name; xml=pdf+'.xml'
    shutil.copy(p,pdf)
    if os.path.exists(xml): os.remove(xml)
    run(['extract',pdf,xml])
    rs=run(['save',pdf,xml]).replace(RW,JW)
    js=open(jsave,encoding='utf-8').read().strip()
    rv=run(['validate',pdf]).replace(RW,JW)
    jv=open(O+'/out/'+name+'.validate.json',encoding='utf-8').read().strip()
    a,b=json.loads(js),json.loads(rs)
    if 'error' in a:
        k='save error same' if a==b else 'save error differs'
    else:
        k='save ok same' if a==b else 'save ok differs'
    stats[k]+=1
    if k.endswith('differs'): ex[k].append((name,js[:300],rs[:300]))
    if 'wrote' in a and 'wrote' in b:
        if rv==jv: stats['validate same']+=1
        else:
            stats['validate differs']+=1
            A,Bj=json.loads(jv),json.loads(rv)
            ai=[(i['code'],i['severity']) for i in A.get('issues',[])]; bi=[(i['code'],i['severity']) for i in Bj.get('issues',[])]
            ex['validate differs'].append((name, str(collections.Counter(ai)-collections.Counter(bi)), str(collections.Counter(bi)-collections.Counter(ai))))
print(dict(stats))
for k,v in ex.items():
    print('==',k,len(v))
    for x in v[:int(os.environ.get('N','6'))]: print('  ',x)

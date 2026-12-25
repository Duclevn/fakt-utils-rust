# pack.py FOLDER ../tests/cases.bin: the files of a folder as copies of what came before and what is new, deflated.
# examples/unpack.rs makes them files again.
import sys,os,zlib,struct
d,out=sys.argv[1:]; B=32; seen={}; all_=bytearray(); body=bytearray()
def num(n): body.extend(struct.pack('<I',n))
names=sorted(os.listdir(d)); num(len(names))
for name in names:
    f=open(os.path.join(d,name),'rb').read(); ops=[]; i=lit=0; 
    while i+B<=len(f):
        at=seen.get(f[i:i+B])
        if at is None: i+=1; continue
        s=i; a=at
        while s>lit and a>0 and f[s-1]==all_[a-1]: s-=1; a-=1
        e=i+B; b=at+B
        while e<len(f) and b<len(all_) and f[e]==all_[b]: e+=1; b+=1
        ops.append((f[lit:s],a,e-s)); i=lit=e
    ops.append((f[lit:],0,0)); base=len(all_); all_+=f
    for p in range(base-base%8,len(all_)-B,8): seen.setdefault(bytes(all_[p:p+B]),p)
    n=name.encode(); body.append(len(n)); body+=n; num(len(ops))
    for l,a,c in ops: num(len(l)); body+=l; num(a); num(c)
z=zlib.compress(bytes(body),9); open(out,'wb').write(z); print(len(names),len(all_),len(body),len(z))

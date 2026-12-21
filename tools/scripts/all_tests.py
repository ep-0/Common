"""Every test in about a minute once it is built (cargo, which runs the test programs one after another, takes six).

    python tools\\scripts\\all_tests.py            all of them, and the documentation's
    python tools\\scripts\\all_tests.py related    the programs with this in their name; nothing is built anew for it

Builds once, then runs several programs at a time, each in its package's folder as cargo would. One that fails beside the
others is run again alone, and only that counts. Refuses while a game (cs2) runs. Output: target\\logs\\all.log."""
import json,os,re,subprocess,sys,time
from concurrent.futures import ThreadPoolExecutor
ROOT=os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))); LOW=subprocess.BELOW_NORMAL_PRIORITY_CLASS
if 'cs2.exe' in subprocess.run(['tasklist'],capture_output=True,text=True).stdout: sys.exit('A game is running.')
only=sys.argv[1] if len(sys.argv)>1 else ''
t=time.time(); cargo=['cargo','test','--workspace','--locked','-j','6']
b=subprocess.run(cargo+['--no-run','--message-format=json'],cwd=ROOT,capture_output=True,text=True,encoding='utf-8',creationflags=LOW)
bins=[]
for l in b.stdout.splitlines():
    if not l.startswith('{'): continue
    m=json.loads(l)
    if m['reason']=='compiler-message' and m['message']['level'] in('error','warning'): print(m['message']['rendered'])
    if m['reason']=='compiler-artifact' and m.get('executable') and m['profile']['test']: bins.append((m['executable'],os.path.dirname(m['manifest_path']),m['target']['name']))
print(f'built in {time.time()-t:.0f} s, {len(bins)} test programs, exit {b.returncode}',flush=True)
if b.returncode: print(b.stderr[-1500:]); sys.exit(1)
bins=[x for x in bins if only in x[2]]
def run(x):
    env=dict(os.environ,CARGO='cargo',CARGO_MANIFEST_DIR=x[1],CARGO_PKG_NAME=os.path.basename(x[1]))
    s=time.time(); r=subprocess.run([x[0]],cwd=x[1],env=env,capture_output=True,text=True,encoding='utf-8',errors='replace',creationflags=LOW)
    return x,r.returncode,r.stdout+r.stderr,time.time()-s
def docs():
    r=subprocess.run(cargo+['--doc','--no-fail-fast'],cwd=ROOT,capture_output=True,text=True,encoding='utf-8',errors='replace',creationflags=LOW)
    return ('doc',ROOT,'documentation'),r.returncode,r.stdout+r.stderr,0
t=time.time()
with ThreadPoolExecutor(5) as pool:
    d=None if only else pool.submit(docs); res=list(pool.map(run,bins,timeout=900)); res+=[d.result()] if d else []
again=[]
for i,(x,code,out,s) in enumerate(res):
    if code and x[0]!='doc': again.append(x[2]); print('failed beside others, alone now:',x[2]); print('\n'.join(l for l in out.splitlines() if 'FAILED' in l or 'panicked' in l)); res[i]=run(x)
os.makedirs(ROOT+r'\target\logs',exist_ok=True); open(ROOT+r'\target\logs\all.log','w',encoding='utf-8').write('\n'.join(f'== {x[2]} ({x[1]}) exit {c}\n{o}' for x,c,o,_ in res))
tot=[0,0,0]
for _,_,o,_ in res:
    for m in re.finditer(r'^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored',o,re.M): tot=[a+int(b) for a,b in zip(tot,m.groups())]
bad=[r for r in res if r[1]]
for x,c,o,_ in bad: print('FAILED',x[2],c,o[-1500:])
print(f'ran in {time.time()-t:.0f} s: passed {tot[0]}, failed {tot[1]}, ignored {tot[2]}; programs {len(res)}, failed {len(bad)}, run twice {again}')
sys.exit(1 if bad else 0)

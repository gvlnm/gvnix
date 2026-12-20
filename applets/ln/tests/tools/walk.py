# walk.py (REVIEW.md round 1, item 5): the reviewer's differential for `ln`.
# Run it from the repository root after `cargo xtask golden ln --suite errors`
# (which builds `target/debug/gvnix-dev`), with the scratch directory created:
#
#     mkdir -p "${TMPDIR:-/tmp}/ln-scratch"   # or set LN_SCRATCH
#     for s in 1 2 3; do python3 applets/ln/tests/tools/walk.py target/debug/gvnix-dev 1500 $s; done
#
# It runs GNU `/usr/bin/ln` and gvnix in two fresh, identical trees per argument vector
# and compares stdout, stderr, the exit code and the resulting tree (link targets,
# link counts, file bytes). GNU's argv[0] prefix is stripped so the two stderr texts
# are comparable. `differ=0` is the requirement, except the one accepted shape
# (REVIEW.md: a `-t DIR` with a getopt error later on the line — `parse()` has no
# file system, `CONTRACT_REQUEST.md` §4): recorded by
# `tests/golden/errors.yaml:ln-order-t-not-a-directory-under-cut`.
import random, subprocess, sys, os, shutil, tempfile
# abspath: every run below has cwd set to the scratch tree, so a relative program path
# would be looked up there.
ub, n, seed = os.path.abspath(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
r = random.Random(seed); env = dict(os.environ, LC_ALL='C.UTF-8')
# Out-of-scope options are refused by design (spec card §3): `-i`, `-b`,
# `-S .x`, `-d`, `-F` are not in the token list, so every case here is a question
# GNU answers. Everything else is the reviewer's list (REVIEW.md round 1).
toks = ['a','b','d','e','nope','d/a','lnk','dang','-s','-f','-n','-T','-t','d','-t','nope','-v','-r','-L','-P','-Q','--bogus','--','-sf','-sfn','-svf','--relative','--no-dereference','--force','--symbolic','--target-directory=d','--verbose','x y','ä']
def mk(root):
    os.makedirs(root+'/d'); os.makedirs(root+'/e')
    open(root+'/a','w').write('A'); open(root+'/b','w').write('B'); open(root+'/x y','w').write('X')
    os.symlink('a', root+'/lnk'); os.symlink('nowhere', root+'/dang'); os.symlink('d', root+'/dl')
def state(root):
    out=[]
    for dp, dns, fns in os.walk(root):
        for nme in sorted(dns+fns):
            p=os.path.join(dp,nme); rel=os.path.relpath(p,root); st=os.lstat(p)
            kind = 'L->'+os.readlink(p) if os.path.islink(p) else ('D' if os.path.isdir(p) else 'F:'+open(p).read()+f':n{st.st_nlink}')
            out.append(rel+' '+kind)
    return sorted(out)
diff=0
# the scratch tree lives in $LN_SCRATCH, or under $TMPDIR (default /tmp); it is
# removed at the end of the run (08 §4: nothing left behind).
SCRATCH = os.environ.get('LN_SCRATCH') or os.path.join(os.environ.get('TMPDIR', '/tmp'), 'ln-scratch')
os.makedirs(SCRATCH, exist_ok=True)
for i in range(n):
    a=[r.choice(toks) for _ in range(r.randint(1,5))]
    res=[]
    for prog in (['/usr/bin/ln'], [ub,'ln']):
        t=tempfile.mkdtemp(dir=SCRATCH); mk(t)
        p=subprocess.run(prog+a, cwd=t, capture_output=True, env=env, stdin=subprocess.DEVNULL)
        res.append((p.stdout, p.stderr.replace(b'/usr/bin/',b''), p.returncode, state(t))); shutil.rmtree(t)
    if res[0]!=res[1]:
        diff+=1
        if diff<=5:
            print('DIFF', a)
            for k,nm in enumerate(['stdout','stderr','rc','tree']):
                if res[0][k]!=res[1][k]: print('  ',nm,'gnu',res[0][k],'\n   ',nm,'ubx',res[1][k])
print(f'runs={n} differ={diff}')

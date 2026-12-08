"""Regenerate the embedded cell observations with a released Linux strop."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

OUT = Path(__file__).parent / 'frames'
SOURCE = '''//! Observatory — a quiet grid for 星図 and 🦀.
use std::fmt;

#[derive(Clone, Copy, Debug)]
pub struct Star {
    pub name: &'static str,
    pub magnitude: f32,
}

impl fmt::Display for Star {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {:.2}", self.name, self.magnitude)
    }
}

// Look for consistent baselines across the fallback faces.
pub const ATLAS: &[Star] = &[
'''

def main():
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp); work = root/'observatory'; work.mkdir()
        env = os.environ | {v:str(root/v) for v in ('HOME','XDG_CONFIG_HOME','XDG_STATE_HOME','XDG_CACHE_HOME')}
        stars = ['Sirius','Canopus','Arcturus','Vega','Capella','Rigel','Procyon']
        (work/'atlas.rs').write_text(SOURCE + ''.join(
            f'    Star {{ name: "{stars[i%len(stars)]} {i:02}", magnitude: {i/10:.1f} }},\n' for i in range(96)) + '];\n')
        (work/'palette.rs').write_text('//! Colour legend\npub const AMBER: u32 = 0xe8a848;\npub const SKY: u32 = 0x79bdde;\n')
        (work/'README.md').write_text('# Observatory\n')
        for name,keys,cols,rows in [('code','',120,40),('files',' f',120,40),('split',':vs palette.rs<cr>',120,40),('cmdline',':set ',120,40),('dense','',432,120)]:
            steps=root/'keys'; log=root/'tape'; log.unlink(missing_ok=True)
            steps.write_text(f'resize {cols} {rows}\nsettle\n'+(f'keys {keys}\nsettle\n' if keys else '')+'frame\n')
            subprocess.run(['strop','headless',steps,'atlas.rs',f'--log={log}','--log-content'],env=env,cwd=work,stdout=subprocess.DEVNULL,check=True)
            frames=(json.loads(line)['fields'].get('value',{}) for line in log.read_text().splitlines())
            frame=[v for v in frames if isinstance(v,dict) and 'cells' in v][-1]
            assert (frame['columns'], frame['rows'])==(cols,rows)
            (OUT/f'{name}.json').write_text(json.dumps(frame,ensure_ascii=False,separators=(',',':'))+'\n')

if __name__=='__main__': main()

"""Compare menu cells with btop 1.3.0. Requires pyte and btop on PATH."""
from btop_visual import capture, ROOT, BINARY
import tempfile
from pathlib import Path

for width,height in [(80,24),(120,40),(160,50)]:
    for name,actions in [('main',[b'm']),('help-selected',[b'm',b'j']),('options',[b'm',b'\r'])]:
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/'btop').mkdir()
            config=root/'btop'/'btop.conf'
            source='color_theme = "Default"\nupdate_ms = 60000\nclock_format = ""\ncheck_temp = False\nshow_battery = False\n'
            config.write_text(source)
            ref=capture(['btop'],width,height,root,actions)
            config.write_text(source)
            actual=capture([BINARY,'--anytop-config',str(config)],width,height,root,actions)
            if name=='options':
                y=max(1,height//2-19)-1
                x=width//2-40
                h=min(height-7,36)//2*2
                coords={(xx,yy) for yy in range(y+6,y+6+h) for xx in range(x,x+78)}
                # The theme inventory and unimplemented options differ by design.
                coords-={(xx,yy) for yy in range(y+9,y+6+h-1) for xx in range(x+1,x+30)}
                coords-={(xx,yy) for yy in range(y+9,y+6+h-1) for xx in range(x+32,x+77)}
            else:
                y=height//2-11
                coords={(width//2-[19,12,12][i]//2-1+j,y+7+3*i+r) for i in range(3) for r in range(3) for j in range([19,12,12][i])}
            mismatches=[(x,y,ref[y][x],actual[y][x]) for x,y in sorted(coords) if ref[y][x]!=actual[y][x]]
            print(name,width,height,'cells',len(coords),'mismatches',len(mismatches))
            for mismatch in mismatches[:8]: print(mismatch)
            assert not mismatches

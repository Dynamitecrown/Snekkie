"""Turn the frames from `cargo run --release --example readme_media` into the
README's GIFs and screenshots in docs/media/. Needs Pillow (pip install pillow)."""
import shutil
from pathlib import Path

from PIL import Image

SRC = Path("target/readme-media")
OUT = Path("docs/media")
WIDTH = 960


def load(path, width=WIDTH):
    img = Image.open(path).convert("RGB")
    return img.resize((width, round(img.height * width / img.width)), Image.LANCZOS)


def gif(name, frames, ms):
    frames = [f.quantize(colors=128, dither=Image.Dither.NONE) for f in frames]
    out = OUT / f"{name}.gif"
    frames[0].save(out, save_all=True, append_images=frames[1:], duration=ms, loop=0, optimize=True)
    print(out, f"{out.stat().st_size // 1024} KiB, {len(frames)} frames")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    # 30 fps captures; Space's starfield is heavy, so it keeps 10 fps at a smaller size.
    for clip, step, width in [("typing", 2, WIDTH), ("find", 2, WIDTH), ("animations", 2, WIDTH), ("space", 3, 720)]:
        paths = sorted((SRC / clip).glob("*.png"))
        frames = [load(p, width) for p in paths[::step]]
        frames += [frames[-1]] * (40 // step)  # rest on the last frame before looping
        gif(clip, frames, 33 * step)
    themes = sorted(SRC.glob("theme-*.png"))
    gif("themes", [load(p) for p in themes], 1500)
    for still in ["hero", "split-view", "paste-review"]:
        shutil.copy(SRC / f"{still}.png", OUT / f"{still}.png")
        print(OUT / f"{still}.png")


if __name__ == "__main__":
    main()

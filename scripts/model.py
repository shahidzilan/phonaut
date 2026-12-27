"""Downloads the speech model that ships inside the app (335 MB) and checks it.
Needed once before building: python scripts/model.py"""
import hashlib
import sys
import urllib.request
from pathlib import Path

NAME = "cohere-transcribe-2.0-nano-Q4_K_M.gguf"
URL = f"https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/{NAME}"
SHA256 = "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81"
PLACE = Path(__file__).parent.parent / "src-tauri" / "models" / NAME


def digest(file):
    with open(file, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


if PLACE.exists() and digest(PLACE) == SHA256:
    sys.exit(print("The model is already there"))
PLACE.parent.mkdir(exist_ok=True)
part = PLACE.with_suffix(".part")
urllib.request.urlretrieve(URL, part, lambda n, size, total: print(f"\r{min(100, n * size * 100 // total)}%", end=""))
if digest(part) != SHA256:
    part.unlink()
    sys.exit("\nThe download is damaged or not the right file. It was deleted, please try again.")
part.replace(PLACE)
print("\nDone")

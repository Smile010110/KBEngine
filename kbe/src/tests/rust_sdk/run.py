"""Generate and test a Rust crate from isolated engine assets, without a live server."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
RES = ROOT / "kbe/res"
ACCOUNT = """<root>
<Properties>
    <type><Type>UINT16</Type><Flags>BASE_AND_CLIENT</Flags><Default>513</Default></type>
</Properties>
<ClientMethods><notice><Arg>REPORT</Arg></notice></ClientMethods>
<BaseMethods>
    <request><Exposed/><Arg>UINT16</Arg></request>
    <internal/>
</BaseMethods>
<CellMethods><cast><Exposed/><Arg>INT32</Arg></cast></CellMethods>
</root>"""
TYPES = """<root>
<REPORT> FIXED_DICT
    <Properties>
        <seq><Type>UINT32</Type></seq>
        <names><Type>ARRAY<of>UNICODE</of></Type></names>
    </Properties>
</REPORT>
</root>"""


def verify(exe, work):
    assets = work / "assets"
    sdk = work / "sdk"
    shutil.copytree(RES / "sdk_templates/server/python_assets", assets)
    account = assets / "entity_defs/Account.def"
    account.write_text(ACCOUNT, encoding="utf-8")
    (assets / "entity_defs/types.xml").write_text(TYPES, encoding="utf-8")
    env = dict(os.environ, KBE_ROOT=str(ROOT), KBE_BIN_PATH=str(exe.parent),
               KBE_RES_PATH=os.pathsep.join(map(str, (RES, assets, assets / "scripts", assets / "res"))),
               KBE_VENV_PATH="", CARGO_TARGET_DIR=str(work / "target"))
    generate = [str(exe), "--clientsdk=rust", f"--outpath={sdk}"]
    handwritten = work / "handwritten"
    handwritten.mkdir()
    manifest = handwritten / "Cargo.toml"
    manifest.write_text("[workspace]", encoding="utf-8")
    protected = subprocess.run([str(exe), "--clientsdk=rust", f"--outpath={handwritten}"],
                               env=env, cwd=work, capture_output=True)
    assert protected.returncode != 0 and manifest.read_text(encoding="utf-8") == "[workspace]"
    for alias in ("true", "false"):
        (assets / "res/server/kbengine.xml").write_text(
            f"<root><cellapp><entitydefAliasID>{alias}</entitydefAliasID>"
            f"<aliasEntityID>{alias}</aliasEntityID></cellapp></root>", encoding="utf-8")
        subprocess.run(generate, env=env, cwd=work, check=True)
        schema = (sdk / "src/schema.rs").read_text(encoding="utf-8")
        assert f"pub const MODULE_ALIAS: bool = {alias};" in schema, schema
        assert "internal(" not in schema
        (sdk / "tests").mkdir()
        shutil.copyfile(HERE / "protocol.rs", sdk / "tests/protocol.rs")
        subprocess.run(["cargo", "test", "--offline", "--test", "protocol"],
                       cwd=sdk, env=env, check=True, timeout=90)

    # Two distinct names normalize to the same Rust field. Fail before deleting the last SDK.
    account.write_text(ACCOUNT.replace("</Properties>",
                       "<type_><Type>UINT16</Type><Flags>BASE_AND_CLIENT</Flags></type_></Properties>"),
                       encoding="utf-8")
    failed = subprocess.run(generate, env=env, cwd=work, capture_output=True)
    assert failed.returncode != 0 and b"duplicate identifier" in failed.stdout + failed.stderr, failed
    assert (sdk / "src/schema.rs").read_text(encoding="utf-8") == schema


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="kbe-rust-") as temp:
        verify(Path(sys.argv[1]).resolve(strict=True), Path(temp))

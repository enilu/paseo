"""Generate independent DOCX content checks without external Python packages."""
import json
import sys
from pathlib import Path
from uuid import uuid4
from xml.sax.saxutils import escape
from zipfile import ZIP_DEFLATED, ZipFile


def main():
    root = Path(sys.argv[1])
    if not root.is_absolute():
        raise SystemExit("Supply an absolute verification directory")
    root.mkdir(parents=True, exist_ok=True)
    cases = []
    for kind in ("new_tab", "existing", "new_workspace"):
        marker = "DOCX_" + kind.upper() + "_" + uuid4().hex
        chinese = "中文正文校验：附件传递与内容读取正常。"
        document = root / (kind + ".docx")
        body = "".join("<w:p><w:r><w:t>" + escape(line) + "</w:t></w:r></w:p>" for line in (marker, chinese))
        with ZipFile(document, "w", ZIP_DEFLATED) as archive:
            archive.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
            archive.writestr("_rels/.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
            archive.writestr("word/document.xml", '<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>' + body + "</w:body></w:document>")
        cases.append({"kind": kind, "path": str(document), "expected": [marker, chinese]})
    (root / "manifest.json").write_text(json.dumps(cases, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({"manifest": str(root / "manifest.json"), "cases": len(cases)}))


if __name__ == "__main__":
    main()

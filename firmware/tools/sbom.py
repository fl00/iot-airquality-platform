#!/usr/bin/env python3
"""CycloneDX SBOM of the firmware, from the packages PlatformIO installed for a build.

Usage, after `pio run -e esp32dev`, from firmware/:
    python3 tools/sbom.py VERSION > iot-airquality-firmware.cdx.json

Lists the libraries of lib_deps and the framework (both linked into the binary), at the
versions PlatformIO actually installed, and fails if one differs from platformio.ini.
"""

import configparser
import glob
import json
import os
import sys
import uuid
from datetime import datetime, timezone

ENV = "esp32dev"
# PlatformIO package metadata carries no licence.
# shortcut: licences of the current dependencies, by hand; add one here with a new dependency.
LICENCES = {
    "nanopb/Nanopb": {"id": "Zlib"},
    "knolleary/PubSubClient": {"id": "MIT"},
    "boschsensortec/BSEC Software Library": {"name": "Bosch BSEC licence (proprietary)"},
    "platformio/framework-arduinoespressif32": {"id": "LGPL-2.1-or-later"},
}


def installed(pattern):
    for path in sorted(glob.glob(pattern)):
        with open(path) as f:
            meta = json.load(f)
        owner = meta["spec"]["owner"]
        component = {
            "type": "framework" if meta["type"] == "tool" else "library",
            "bom-ref": f"{owner}/{meta['name']}@{meta['version']}",
            "group": owner,
            "name": meta["name"],
            "version": meta["version"],
        }
        licence = LICENCES.get(f"{owner}/{meta['name']}")
        if licence:
            component["licenses"] = [{"license": licence}]
        yield component


def main():
    version = sys.argv[1]
    core = os.environ.get("PLATFORMIO_CORE_DIR", os.path.expanduser("~/.platformio"))
    libs = list(installed(f".pio/libdeps/{ENV}/*/.piopm"))
    frameworks = list(installed(f"{core}/packages/framework-*/.piopm"))

    ini = configparser.ConfigParser(interpolation=None, inline_comment_prefixes=(";",))
    ini.read("platformio.ini")
    pinned = {}
    for line in ini[f"env:{ENV}"]["lib_deps"].split("\n"):
        if line.strip():
            name, _, wanted = line.partition("@")
            pinned[name.strip()] = wanted.strip()
    found = {f"{c['group']}/{c['name']}": c["version"] for c in libs}
    if found != pinned or not frameworks:
        sys.exit(f"installed {found} (frameworks: {len(frameworks)}), platformio.ini pins {pinned}")

    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid4()}",
        "version": 1,
        "metadata": {
            "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "component": {"type": "firmware", "bom-ref": "iot-airquality-firmware",
                          "name": "iot-airquality-firmware", "version": version},
        },
        "components": libs + frameworks,
        "dependencies": [{"ref": "iot-airquality-firmware",
                          "dependsOn": [c["bom-ref"] for c in libs + frameworks]}],
    }
    json.dump(bom, sys.stdout, indent=2)
    print()


if __name__ == "__main__":
    main()

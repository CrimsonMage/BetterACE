#!/usr/bin/env python3
"""Compile the pinned GDLE PlayerModule serializer for synthetic layout uploads."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

GDLE_PIN = "353cbab52ef7da2b7063bc3e3f008461d8531693"
RETAIL_PIN = "da50a01324b658ff3b9bbc0ccc69094671865cff"
PHAT = "Source/PhatSDK/"

HARNESS = r'''
struct ShortCutManager {
    void Pack(BinaryWriter *) { std::abort(); }
};
struct EmptySpellBar {
    void Pack(BinaryWriter *writer) { writer->Write<uint32_t>(0); }
};
struct PlayerModule {
    void SetPackHeader(uint32_t *header);
    void Pack(BinaryWriter *writer);

    ShortCutManager *shortcuts_ = nullptr;
    uint32_t options_ = 7;
    EmptySpellBar favorite_spells_[8];
    PackableHashTable<uint32_t, int32_t> *desired_comps_ = nullptr;
    uint32_t spell_filters_ = 0x3fff;
    uint32_t options2_ = 17;
    GenericQualitiesData *m_pPlayerOptionsData = nullptr;
    unsigned int windowDataLength = 0;
    const BYTE *windowData = nullptr;
};
'''

MAIN = r'''
void emit(const char *name, GenericQualitiesData &qualities, bool has_layout) {
    static constexpr BYTE layout[] = {0x94, 0, 0xff, 0x80, 7, 0, 0x31, 0};
    PlayerModule module;
    module.m_pPlayerOptionsData = &qualities;
    module.windowDataLength = has_layout ? sizeof(layout) : 0;
    module.windowData = layout;
    BinaryWriter writer;
    module.Pack(&writer);
    std::printf("%s,%u,", name, writer.GetSize() - module.windowDataLength);
    for (unsigned int i = 0; i < writer.GetSize(); ++i)
        std::printf("%02x", static_cast<unsigned int>(writer.GetData()[i]));
    std::printf(",");
    for (unsigned int i = 0; i < module.windowDataLength; ++i)
        std::printf("%02x", static_cast<unsigned int>(layout[i]));
    std::printf("\n");
}

int main() {
    GenericQualitiesData qualities;
    PackableHashTable<uint32_t, std::string> strings;
    strings[1] = "%H:%M";
    qualities.m_pStrStatsTable = &strings;
    emit("timestamp_property_and_layout", qualities, true);

    PackableHashTable<uint32_t, int32_t> ints, bools;
    PackableHashTable<uint32_t, double> doubles;
    ints[2] = -47;
    bools[3] = 1;
    doubles[4] = 2.625;
    doubles[5] = -18.075;
    strings[9] = "";
    qualities.m_pIntStatsTable = &ints;
    qualities.m_pBoolStatsTable = &bools;
    qualities.m_pFloatStatsTable = &doubles;
    emit("all_quality_tables_and_layout", qualities, true);
    emit("all_quality_tables_without_layout", qualities, false);
}
'''


def between(source, start, end):
    return source[source.index(start):source.index(end)]


parser = argparse.ArgumentParser()
parser.add_argument("--gdle", type=Path, required=True)
parser.add_argument("--retail", type=Path, required=True)
parser.add_argument("--cxx", default="c++")
args = parser.parse_args()
metadata = [
    f"# GDLE {GDLE_PIN}; original PlayerModule and GenericQualitiesData serializers",
    "# Original PackableHashTable and BinaryWriter; empty spell bars and host types adapted",
]


def source(root, relative):
    blob = (root / relative).read_bytes()
    metadata.append(f"# {relative} sha256={hashlib.sha256(blob).hexdigest()}")
    return blob.decode()


module = source(args.gdle, PHAT + "PlayerModule.cpp")
module_header = source(args.gdle, PHAT + "PlayerModule.h")
packable = source(args.gdle, PHAT + "Support/Packable.h")
writer_header = source(args.gdle, PHAT + "Support/BinaryWriter.h")
writer = source(args.gdle, PHAT + "Support/BinaryWriter.cpp")
reader_header = source(args.gdle, PHAT + "Support/BinaryReader.h")
reader = source(args.gdle, PHAT + "Support/BinaryReader.cpp")
metadata.append(f"# Retail layout evidence only at {RETAIL_PIN}; no client source compiled")
for path in ("PlayerModule.cpp", "GenericQualitiesData.cpp", "PackableHashTable.cpp", "AC1Legacy__PStringBase.cpp"):
    source(args.retail, path)

# The adapted declarations supply only the packers' dependencies. GDLE's
# non-serialized object state, Windows header, and unrelated helpers are omitted.
program = r'''
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstdint>
#include <cstring>
#include <list>
#include <map>
#include <memory>
#include <string>
#include <strings.h>
#include <type_traits>
using BYTE = uint8_t;
using WORD = uint16_t;
using BOOL = int;
using std::min;
using std::max;
#define HIWORD(value) ((value) >> 16)
#define LOWORD(value) ((value) & 0xffff)
#define TRUE 1
#define FALSE 0
#define stricmp strcasecmp
#define _DEBUG 1
'''
program += writer_header.replace("#pragma once", "")
program += reader_header.replace("#pragma once", "")
program += between(packable, "class BinaryReader;", "template<typename KeyType, typename ValueType, typename KeyPackType = uint32_t, int DefaultBucketSize = 0x10>")
program += between(module_header, "class GenericQualitiesData", "class BasePropertyValue")
program += "GenericQualitiesData::~GenericQualitiesData() = default;\n"
program += HARNESS
program += between(module, "DEFINE_PACK(GenericQualitiesData)", "DEFINE_PACK(BaseProperty)")
program += between(module, "void PlayerModule::SetPackHeader", "DEFINE_UNPACK(PlayerModule)")
program += between(writer, "BinaryWriter::BinaryWriter()", "void BinaryWriter::AppendWStringFromString")
program += between(reader, "void BinaryReader::ReadAlign()", "char *BinaryReader::ReadSerializedString()")
program += between(reader, "uint32_t BinaryReader::GetLastError()", "uint32_t BinaryReader::GetDataRemaining()")
program += MAIN

with tempfile.TemporaryDirectory(prefix="bace-ui-layout-") as tmp:
    directory = Path(tmp)
    source_path = directory / "oracle.cpp"
    executable = directory / "oracle"
    source_path.write_text(program)
    subprocess.run([args.cxx, "-std=c++20", str(source_path), "-o", str(executable)], check=True)
    output = subprocess.check_output([str(executable)], text=True)

fixture = Path(__file__).resolve().parent.parent / "tests/fixtures/ui_layout_input.csv"
fixture.write_text("\n".join(metadata) + "\n# name,prefix_len,options_payload,layout_bytes\n" + output)

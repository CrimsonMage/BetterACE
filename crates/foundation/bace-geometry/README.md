# bace-geometry

Status: foundation.

Frames, shapes, bounds and geometric primitives.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.

`Vec3::retail_offset_to` implements GDLEnhanced
`353cbab52ef7da2b7063bc3e3f008461d8531693`,
`Source/PhatSDK/Frame.cpp` (Position::get_offset) and
`Source/PhatSDK/LandDefs.cpp` (get_block_offset). It uses the retail land
metric of eight 24-metre squares per block, verified by the runtime terrain
adapter. Movement correction and the six-metre casting check compare 3D
distances in this frame. The helper cannot accept a client pose or perform
geometry admission. Boundary fixtures live in the runtime movement tests
and `bace-magic/tests/casting.rs`.

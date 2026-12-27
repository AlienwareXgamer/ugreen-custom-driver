# Third-Party Notices

## Sony Corporation AOSP `libldac` (Apache License 2.0)

Track B (`crates/max5s-ldac-worker`) supports linking the official Android Open Source Project `libldac` **encoder** (`libldacBT_enc` + `libldacBT_abr`) licensed under the **Apache License, Version 2.0**:

- Copyright (C) 2013–2016 Sony Corporation
- Source License: Apache License, Version 2.0 (`http://www.apache.org/licenses/LICENSE-2.0`)
- Components Used: Encoder & ABR rate-control (`ldacBT.c`, `ldaclib.c`, `ldacBT_abr.c`) only.
- Clean-Room Boundaries:
  1. **Zero proprietary or extracted decoder code** is included anywhere in this repository.
  2. **Zero Sony commercial "LDAC™" logo images or trademark assets** are bundled or redistributed.
  3. Default daily-driver builds exclude `crates/max5s-ldac-worker` and contain zero unsigned `.sys` kernel drivers.

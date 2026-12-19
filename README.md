# simple_HDR_HIF_viewer
A  pure rust HDR viewer of HIF  and HEIF files.

The purpose of this program is to view Sony HIF files with as high as quality possible on Windows. The secondary goal is to create it in pure rust to realize a reasonable speed.

The program is based on the example wgpu project 03_hdr_surface and makes use of the pure rust "heic-decoder".
Further, it also makes use of numrs2 to create easy and readable rust code for the image processing.


adb -s emulator-5554 install -r .\target\x\release\android\simple_HDR_HIF_viewerapk






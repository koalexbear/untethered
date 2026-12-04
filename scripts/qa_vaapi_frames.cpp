// Exercise the encoder's upload with the layouts a VA driver can return.
// From the repo root, with the libva and libyuv development headers:
//   src=rust-client/vendor/webrtc-sys/src/vaapi
//   c++ -std=c++20 scripts/qa_vaapi_frames.cpp "$src/i420_upload.cpp" -lyuv -o /tmp/qa-vaapi
//   /tmp/qa-vaapi
#include <array>
#include <cassert>

#include "../rust-client/vendor/webrtc-sys/src/vaapi/i420_upload.h"

namespace {
constexpr int w = 6, h = 4;
constexpr int sy = 8, su = 5, sv = 7;  // All three input rows have padding.
VAImage image{};
std::array<uint8_t, 160> mapped, surface;
bool staging, map_failed, put_called, released;
}  // namespace

VAStatus vaDeriveImage(VADisplay, VASurfaceID, VAImage* out) {
  if (staging) return VA_STATUS_ERROR_OPERATION_FAILED;
  *out = image;
  return VA_STATUS_SUCCESS;
}
VAStatus vaCreateImage(VADisplay, VAImageFormat* format, int width, int height,
                       VAImage* out) {
  assert(staging && width == w && height == h);
  if (format->fourcc != image.format.fourcc)
    return VA_STATUS_ERROR_UNSUPPORTED_RT_FORMAT;
  *out = image;
  return VA_STATUS_SUCCESS;
}
VAStatus vaMapBuffer(VADisplay, VABufferID, void** data) {
  if (map_failed) return VA_STATUS_ERROR_OPERATION_FAILED;
  *data = staging ? mapped.data() : surface.data();
  return VA_STATUS_SUCCESS;
}
VAStatus vaUnmapBuffer(VADisplay, VABufferID) {
  assert(!map_failed);
  return VA_STATUS_SUCCESS;
}
VAStatus vaPutImage(VADisplay, VASurfaceID, VAImageID, int sx, int sy,
                    unsigned sw, unsigned sh, int dx, int dy, unsigned dw,
                    unsigned dh) {
  assert(staging && !map_failed && !released && !put_called);
  assert(sx == 0 && sy == 0 && dx == 0 && dy == 0 && sw == w && dw == w &&
         sh == h && dh == h);
  surface = mapped;
  put_called = true;
  return VA_STATUS_SUCCESS;
}
VAStatus vaDestroyImage(VADisplay, VAImageID) {
  assert(!released);
  released = true;
  return VA_STATUS_SUCCESS;
}

int main() {
  std::array<uint8_t, sy * h> y{};
  std::array<uint8_t, su * h / 2> u{};
  std::array<uint8_t, sv * h / 2> v{};
  for (int row = 0; row < h; ++row) {
    for (int x = 0; x < w; ++x) y[row * sy + x] = 16 + row * w + x;
  }
  for (int row = 0; row < h / 2; ++row) {
    for (int x = 0; x < w / 2; ++x) {
      u[row * su + x] = 72 + row * w + x;
      v[row * sv + x] = 192 + row * w + x;
    }
  }
  const livekit_ffi::I420Frame frame{w,        h,  y.data(), u.data(),
                                     v.data(), sy, su,       sv};
  image.width = w;
  image.height = h;
  image.data_size = surface.size();
  image.offsets[0] = 3;
  image.offsets[1] = 67;
  image.offsets[2] = 103;
  image.pitches[0] = 16;
  image.pitches[1] = 11;
  image.pitches[2] = 13;
  for (auto format :
       {VA_FOURCC_NV12, VA_FOURCC_I420, VA_FOURCC_YV12, VA_FOURCC_YUY2}) {
    image.format.fourcc = format;
    const bool packed = format == VA_FOURCC_YUY2;
    image.num_planes = packed ? 1 : format == VA_FOURCC_NV12 ? 2 : 3;
    std::array<uint8_t, 160> expected;
    expected.fill(0xee);
    for (int row = 0; row < h; ++row) {
      for (int x = 0; x < w; ++x) {
        int at =
            image.offsets[0] + row * image.pitches[0] + (packed ? 2 * x : x);
        expected[at] = y[row * sy + x];
        uint8_t cb = u[(row / 2) * su + x / 2], cr = v[(row / 2) * sv + x / 2];
        if (packed) {
          expected[at + 1] = x % 2 ? cr : cb;
        } else if (format == VA_FOURCC_NV12) {
          expected[image.offsets[1] + (row / 2) * image.pitches[1] + x] =
              x % 2 ? cr : cb;
        } else {
          int up = format == VA_FOURCC_I420 ? 1 : 2, vp = 3 - up;
          expected[image.offsets[up] + (row / 2) * image.pitches[up] + x / 2] =
              cb;
          expected[image.offsets[vp] + (row / 2) * image.pitches[vp] + x / 2] =
              cr;
        }
      }
    }
    for (bool indirect : {false, true}) {
      if (indirect && format != VA_FOURCC_NV12 && format != VA_FOURCC_I420)
        continue;
      staging = indirect;
      mapped.fill(0xee);
      surface.fill(0xee);
      put_called = released = false;
      assert(livekit_ffi::UploadI420(nullptr, 0, frame) == VA_STATUS_SUCCESS);
      assert(surface == expected && put_called == staging && released);
    }
  }
  image.format.fourcc = VA_FOURCC_NV12;
  staging = true;
  map_failed = true;
  put_called = released = false;
  assert(livekit_ffi::UploadI420(nullptr, 0, frame) ==
         VA_STATUS_ERROR_OPERATION_FAILED);
  assert(released && !put_called);
}

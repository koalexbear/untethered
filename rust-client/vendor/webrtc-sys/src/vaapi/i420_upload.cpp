#include "i420_upload.h"

#include "libyuv/convert.h"
#include "libyuv/convert_from.h"

namespace livekit_ffi {

static VAStatus CopyImage(const I420Frame& src, const VAImage& image,
                          uint8_t* data) {
  const int width = src.width, height = src.height;
  if (!data || width > image.width || height > image.height) {
    return VA_STATUS_ERROR_INVALID_IMAGE;
  }
  const int cw = (width + 1) / 2, ch = (height + 1) / 2;
  auto fits = [&](unsigned plane, unsigned bytes, int rows) {
    return plane < image.num_planes && image.pitches[plane] >= bytes &&
           image.offsets[plane] + uint64_t(image.pitches[plane]) * (rows - 1) +
                   bytes <=
               image.data_size;
  };
  const auto* pitch = image.pitches;
  const auto* offset = image.offsets;
  int result;
  switch (image.format.fourcc) {
    case VA_FOURCC_NV12:
      if (!fits(0, width, height) || !fits(1, 2 * cw, ch))
        return VA_STATUS_ERROR_INVALID_IMAGE;
      result =
          libyuv::I420ToNV12(src.y, src.stride_y, src.u, src.stride_u, src.v,
                             src.stride_v, data + offset[0], pitch[0],
                             data + offset[1], pitch[1], width, height);
      break;
    case VA_FOURCC_I420:
    case VA_FOURCC_YV12: {
      if (!fits(0, width, height) || !fits(1, cw, ch) || !fits(2, cw, ch))
        return VA_STATUS_ERROR_INVALID_IMAGE;
      const int u = image.format.fourcc == VA_FOURCC_I420 ? 1 : 2;
      const int v = 3 - u;
      result = libyuv::I420Copy(src.y, src.stride_y, src.u, src.stride_u, src.v,
                                src.stride_v, data + offset[0], pitch[0],
                                data + offset[u], pitch[u], data + offset[v],
                                pitch[v], width, height);
      break;
    }
    case VA_FOURCC_YUY2:
      if (!fits(0, 4 * cw, height)) return VA_STATUS_ERROR_INVALID_IMAGE;
      result = libyuv::I420ToYUY2(src.y, src.stride_y, src.u, src.stride_u,
                                  src.v, src.stride_v, data + offset[0],
                                  pitch[0], width, height);
      break;
    default:
      return VA_STATUS_ERROR_UNSUPPORTED_RT_FORMAT;
  }
  return result == 0 ? VA_STATUS_SUCCESS : VA_STATUS_ERROR_INVALID_IMAGE;
}

VAStatus UploadI420(VADisplay display, VASurfaceID surface,
                    const I420Frame& src) {
  VAImage image{};
  const bool derived =
      vaDeriveImage(display, surface, &image) == VA_STATUS_SUCCESS;
  if (!derived) {
    // A created image is staging memory, not a view of the encode surface.
    VAImageFormat format{};
    format.fourcc = VA_FOURCC_NV12;
    format.byte_order = VA_LSB_FIRST;
    format.bits_per_pixel = 12;
    VAStatus status =
        vaCreateImage(display, &format, src.width, src.height, &image);
    if (status != VA_STATUS_SUCCESS) {
      format.fourcc = VA_FOURCC_I420;
      status = vaCreateImage(display, &format, src.width, src.height, &image);
      if (status != VA_STATUS_SUCCESS) return status;
    }
  }

  void* data = nullptr;
  VAStatus status = vaMapBuffer(display, image.buf, &data);
  if (status == VA_STATUS_SUCCESS) {
    status = CopyImage(src, image, static_cast<uint8_t*>(data));
    VAStatus unmap = vaUnmapBuffer(display, image.buf);
    if (status == VA_STATUS_SUCCESS) status = unmap;
  }
  if (status == VA_STATUS_SUCCESS && !derived) {
    status = vaPutImage(display, surface, image.image_id, 0, 0, src.width,
                        src.height, 0, 0, src.width, src.height);
  }
  VAStatus destroy = vaDestroyImage(display, image.image_id);
  return status == VA_STATUS_SUCCESS ? destroy : status;
}

}  // namespace livekit_ffi

#ifndef LIVEKIT_VAAPI_I420_UPLOAD_H_
#define LIVEKIT_VAAPI_I420_UPLOAD_H_

#include <stdint.h>
#include <va/va.h>

namespace livekit_ffi {

struct I420Frame {
  int width, height;
  const uint8_t* y;
  const uint8_t* u;
  const uint8_t* v;
  int stride_y, stride_u, stride_v;
};

VAStatus UploadI420(VADisplay display, VASurfaceID surface,
                    const I420Frame& src);

}  // namespace livekit_ffi
#endif

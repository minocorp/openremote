#pragma once

#include <stddef.h>
#include <stdint.h>

typedef struct OpenRemote OpenRemote;

typedef void (*openremote_on_message)(void *ctx, const uint8_t *bytes, size_t len);

OpenRemote *openremote_new(openremote_on_message on_message, void *ctx);

void openremote_send(OpenRemote *core, const uint8_t *intent, size_t len);

void openremote_input(OpenRemote *core, uint64_t session, const uint8_t *input, size_t len);

int32_t openremote_attach_surface(OpenRemote *core,
                                  uint64_t session,
                                  void *surface,
                                  uint32_t width,
                                  uint32_t height,
                                  uint32_t scale_milli);

void openremote_resize_surface(OpenRemote *core,
                               uint64_t session,
                               uint32_t width,
                               uint32_t height,
                               uint32_t scale_milli);

void openremote_detach_surface(OpenRemote *core, uint64_t session);

void openremote_free(OpenRemote *core);

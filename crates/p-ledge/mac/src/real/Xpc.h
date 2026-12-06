// What the Swift of the holder and of its test tool takes from C: XPC's error objects and types are macros there.

#include <xpc/xpc.h>

static inline xpc_object_t _Nonnull holder_requirement_error(void) { return XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT; }
static inline xpc_object_t _Nonnull holder_invalid_error(void) { return XPC_ERROR_CONNECTION_INVALID; }
static inline xpc_object_t _Nonnull holder_interrupted_error(void) { return XPC_ERROR_CONNECTION_INTERRUPTED; }

static inline bool holder_is_message(xpc_object_t _Nonnull object) {
    return xpc_get_type(object) == XPC_TYPE_DICTIONARY;
}
static inline bool holder_is_connection(xpc_object_t _Nonnull object) {
    return xpc_get_type(object) == XPC_TYPE_CONNECTION;
}

static inline const char * _Nullable holder_error_text(xpc_object_t _Nonnull error) {
    return xpc_dictionary_get_string(error, XPC_ERROR_KEY_DESCRIPTION);
}

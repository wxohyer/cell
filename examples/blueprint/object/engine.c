// Freestanding Core Wasm fixture matching engine.api.json. No WASI or Rust glue.
typedef unsigned char Byte;
typedef unsigned int U32;
typedef long long I64;
static Byte request[128], response[128];
static U32 descriptor[2], allocations;

U32 cell_node_v2_abi_version(void) { return 2; }
U32 cell_node_v2_alloc(U32 n) {
    if (++allocations == 1 && n <= sizeof(request)) return (U32)request;
    if (allocations == 2 && n == 8) return (U32)descriptor;
    return 0;
}
static int same(const Byte *a, const char *b, U32 n) {
    for (U32 i = 0; i < n; ++i) if (a[i] != (Byte)b[i]) return 0;
    return 1;
}
static void copy(Byte *a, const char *b, U32 n) {
    for (U32 i = 0; i < n; ++i) a[i] = b[i];
}
static U32 done(U32 length) {
    descriptor[0] = (U32)response;
    descriptor[1] = length;
    return 0;
}
U32 cell_node_v2_invoke(U32 entry, U32 ptr, U32 len, U32 desc) {
    if (entry > 2 || ptr != (U32)request || desc != (U32)descriptor ||
        len != (entry == 0 ? 31 : entry == 1 ? 64 : 55) ||
        !same(request, "CELLNF\2\0\1", 9) || request[9] != (entry == 2 ? 1 : 2) ||
        !same(request+10, "\0\0\0", 3)) return 1;
    static const char state[] = "\11\2\0\0\0\5\0\0\0angle\3";
    static const char cycles_key[] = "\6\0\0\0cycles\2";
    if (!entry && (request[13] != 3 || request[22] != 2)) return 2;
    if (entry && (!same(request+13, state, 15) || !same(request+36, cycles_key, 11))) return 2;
    double angle;
    I64 cycles;
    __builtin_memcpy(&angle, request+(entry ? 28 : 14), 8);
    __builtin_memcpy(&cycles, request+(entry ? 47 : 23), 8);
    if (!(angle >= 0 && angle < 720 && cycles >= 0)) return 3;
    copy(response, "CELLNF\2\0\2\1\0\0\0", 13);
    if (entry == 2) {
        response[13] = 3;
        __builtin_memcpy(response+14, &angle, 8);
        return done(22);
    }
    int crossed = 0;
    if (entry == 1) {
        if (request[55] != 3) return 2;
        double delta;
        __builtin_memcpy(&delta, request+56, 8);
        if (!(delta >= 0 && delta <= 720) ||
            (angle+delta >= 720 && cycles == 0x7fffffffffffffffLL)) {
            static const char error[] = "CELLNF\2\0\3\14\0\0\0invalid_step\5\0\0\0range";
            copy(response, error, sizeof(error)-1);
            return done(sizeof(error)-1);
        }
        angle += delta;
        if (angle >= 720) { angle -= 720; ++cycles; crossed = 1; }
    }
    copy(response+13, state, 15);
    __builtin_memcpy(response+28, &angle, 8);
    copy(response+36, cycles_key, 11);
    __builtin_memcpy(response+47, &cycles, 8);
    if (!entry) return done(55);
    response[9] = 2;
    copy(response+55, "\10\0\0\0\0\2\0\0\0\0\0\0\0\0", 14);
    response[56] = crossed;
    return done(crossed ? 69 : 60);
}

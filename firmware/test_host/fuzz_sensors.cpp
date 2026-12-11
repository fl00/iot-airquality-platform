// libFuzzer target: the PMS7003 (UART) and SCD41 (I2C) parsers read bytes from the sensors.
// They must never read out of bounds, and must only return values the sensors can produce.
// Build and run: fuzz.sh.
#include <assert.h>
#include <stddef.h>
#include <stdint.h>
#include "pms7003.h"
#include "scd4x.h"

extern "C" int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    Pms7003Parser parser;
    PmsAccumulator acc;
    for (size_t i = 0; i < size; i++)
        if (parser.feed(data[i])) acc.add(parser.frame());
    float pm25, pm10;
    if (acc.take(&pm25, &pm10)) assert(pm25 >= 0.0f && pm25 <= 65535.0f && pm10 >= 0.0f && pm10 <= 65535.0f);

    uint16_t co2;
    float temp, rh;
    if (size >= 9 && scd4x_parse_measurement(data, &co2, &temp, &rh))
        assert(temp >= -45.0f && temp <= 130.0f && rh >= 0.0f && rh <= 100.0f);
    return 0;
}

// Acceso desde Rust a Signalsmith Stretch, siempre en estéreo y por canales separados.
#include <new>

#include "signalsmith-stretch.h"

using Stretch = signalsmith::stretch::SignalsmithStretch<float>;

extern "C" {

void *kompas_stretch_new(float sample_rate) {
    auto *s = new (std::nothrow) Stretch(1);
    if (s) s->presetDefault(2, sample_rate);
    return s;
}

void kompas_stretch_free(void *handle) { delete static_cast<Stretch *>(handle); }

int kompas_stretch_block(void *handle) {
    auto *s = static_cast<Stretch *>(handle);
    return s->blockSamples() + s->intervalSamples();
}

int kompas_stretch_input_latency(void *handle) {
    return static_cast<Stretch *>(handle)->inputLatency();
}

int kompas_stretch_output_latency(void *handle) {
    return static_cast<Stretch *>(handle)->outputLatency();
}

// Olvida lo anterior y toma `count` muestras previas como punto de partida.
void kompas_stretch_start(void *handle, const float *left, const float *right, int count, double speed) {
    auto *s = static_cast<Stretch *>(handle);
    const float *in[2] = {left, right};
    s->reset();
    s->seek(in, count, speed);
}

// Cambia el tono. Por encima de `limit` (relativo a la frecuencia de muestreo) se
// conserva el timbre de los agudos.
void kompas_stretch_key(void *handle, double semitones, float limit) {
    static_cast<Stretch *>(handle)->setTransposeSemitones(float(semitones), limit);
}

void kompas_stretch_process(void *handle, const float *in_left, const float *in_right, int in_count,
                            float *out_left, float *out_right, int out_count) {
    const float *in[2] = {in_left, in_right};
    float *out[2] = {out_left, out_right};
    static_cast<Stretch *>(handle)->process(in, in_count, out, out_count);
}

}

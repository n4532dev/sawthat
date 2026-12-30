#define COBJMACROS
#include <d3d11.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_d3d11va.h>
#include <libavutil/opt.h>
#include <libavutil/time.h>
#include <stdio.h>
#include <string.h>

typedef struct ZyVideo {
    AVCodecContext *ctx;
    AVBufferRef *device;
    AVBufferRef *frames;
    int upload;
} ZyVideo;

typedef struct ZyAudio {
    AVCodecContext *ctx;
    AVFrame *frame;
} ZyAudio;

typedef struct ZyParams {
    AVCodecParameters *par;
    AVRational tb;
} ZyParams;

typedef struct ZyMux {
    AVFormatContext *fmt;
    AVRational *tb;
    const volatile uint8_t *stop;
    int64_t deadline;
} ZyMux;

#define LIVE_CONNECT_TIME 15000000
#define LIVE_WRITE_TIME 10000000
#define LIVE_CLOSE_TIME 2000000

static AVBufferRef *wrap_device(ID3D11Device *device) {
    AVBufferRef *ref = av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_D3D11VA);
    if (!ref) return NULL;
    AVD3D11VADeviceContext *hw = ((AVHWDeviceContext *)ref->data)->hwctx;
    ID3D11Device_AddRef(device);
    hw->device = device;
    if (av_hwdevice_ctx_init(ref) < 0) av_buffer_unref(&ref);
    return ref;
}

static AVBufferRef *make_frames(AVBufferRef *device, int width, int height) {
    AVBufferRef *ref = av_hwframe_ctx_alloc(device);
    if (!ref) return NULL;
    AVHWFramesContext *frames = (AVHWFramesContext *)ref->data;
    frames->format = AV_PIX_FMT_D3D11;
    frames->sw_format = AV_PIX_FMT_NV12;
    frames->width = width;
    frames->height = height;
    frames->initial_pool_size = 0;
    ((AVD3D11VAFramesContext *)frames->hwctx)->BindFlags = D3D11_BIND_RENDER_TARGET;
    if (av_hwframe_ctx_init(ref) < 0) av_buffer_unref(&ref);
    return ref;
}

void zy_video_close(ZyVideo *v) {
    if (!v) return;
    avcodec_free_context(&v->ctx);
    av_buffer_unref(&v->frames);
    av_buffer_unref(&v->device);
    av_free(v);
}

ZyVideo *zy_video_open(const char *name, ID3D11Device *device, int width, int height, int fps, int64_t bitrate, int live) {
    const AVCodec *codec = avcodec_find_encoder_by_name(name);
    if (!codec) return NULL;
    ZyVideo *v = av_mallocz(sizeof(*v));
    v->device = wrap_device(device);
    if (!v->device) goto fail;
    v->frames = make_frames(v->device, width, height);
    if (!v->frames) goto fail;

    int nvenc = strstr(name, "nvenc") != NULL;
    int amf = strstr(name, "amf") != NULL;
    int qsv = strstr(name, "qsv") != NULL;
    v->upload = !nvenc && !amf;

    AVCodecContext *c = v->ctx = avcodec_alloc_context3(codec);
    c->width = width;
    c->height = height;
    c->time_base = (AVRational){1, fps};
    c->framerate = (AVRational){fps, 1};
    c->sample_aspect_ratio = (AVRational){1, 1};
    c->gop_size = fps * 2;
    c->max_b_frames = 0;
    c->bit_rate = bitrate;
    c->rc_max_rate = live ? bitrate : bitrate * 3 / 2;
    c->rc_buffer_size = (int)FFMIN(live ? bitrate : bitrate * 2, INT_MAX);
    c->color_range = AVCOL_RANGE_MPEG;
    c->colorspace = AVCOL_SPC_BT709;
    c->color_primaries = AVCOL_PRI_BT709;
    c->color_trc = AVCOL_TRC_BT709;
    c->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    if (v->upload) {
        c->pix_fmt = AV_PIX_FMT_NV12;
    } else {
        c->pix_fmt = AV_PIX_FMT_D3D11;
        c->sw_pix_fmt = AV_PIX_FMT_NV12;
        c->hw_frames_ctx = av_buffer_ref(v->frames);
    }

    if (nvenc) {
        av_opt_set(c->priv_data, "preset", "p4", 0);
        av_opt_set(c->priv_data, "tune", "hq", 0);
        av_opt_set(c->priv_data, "rc", live ? "cbr" : "vbr", 0);
        av_opt_set(c->priv_data, "forced-idr", "1", 0);
        av_opt_set(c->priv_data, "spatial-aq", "1", 0);
        av_opt_set(c->priv_data, "delay", "4", 0);
    } else if (amf) {
        av_opt_set(c->priv_data, "usage", "transcoding", 0);
        av_opt_set(c->priv_data, "quality", "balanced", 0);
        av_opt_set(c->priv_data, "rc", live ? "cbr" : "vbr_peak", 0);
        av_opt_set(c->priv_data, "forced_idr", "1", 0);
    } else if (qsv) {
        av_opt_set(c->priv_data, "preset", "faster", 0);
        av_opt_set(c->priv_data, "forced_idr", "1", 0);
    } else if (strstr(name, "_mf")) {
        if (live) av_opt_set(c->priv_data, "rate_control", "cbr", 0);
    } else {
        av_opt_set(c->priv_data, "preset", "veryfast", 0);
        av_opt_set(c->priv_data, "forced-idr", "1", 0);
        av_opt_set(c->priv_data, "tune", "zerolatency", 0);
    }

    if (avcodec_open2(c, codec, NULL) < 0) goto fail;
    return v;
fail:
    zy_video_close(v);
    return NULL;
}

AVFrame *zy_video_frame(ZyVideo *v, ID3D11Texture2D **texture, int *index) {
    AVFrame *frame = av_frame_alloc();
    if (!frame) return NULL;
    if (av_hwframe_get_buffer(v->frames, frame, 0) < 0) {
        av_frame_free(&frame);
        return NULL;
    }
    *texture = (ID3D11Texture2D *)frame->data[0];
    *index = (int)(intptr_t)frame->data[1];
    return frame;
}

void zy_frame_free(AVFrame *frame) {
    av_frame_free(&frame);
}

int zy_video_send(ZyVideo *v, AVFrame *frame, int64_t pts, int key) {
    if (!frame) return avcodec_send_frame(v->ctx, NULL);
    AVFrame *input = frame;
    if (v->upload) {
        input = av_frame_alloc();
        input->format = AV_PIX_FMT_NV12;
        int err = av_hwframe_transfer_data(input, frame, 0);
        if (err < 0) {
            av_frame_free(&input);
            return err;
        }
    }
    input->pts = pts;
    input->duration = 1;
    input->pict_type = key ? AV_PICTURE_TYPE_I : AV_PICTURE_TYPE_NONE;
    input->color_range = AVCOL_RANGE_MPEG;
    input->colorspace = AVCOL_SPC_BT709;
    input->color_primaries = AVCOL_PRI_BT709;
    input->color_trc = AVCOL_TRC_BT709;
    int err = avcodec_send_frame(v->ctx, input);
    if (input != frame) av_frame_free(&input);
    return err;
}

static AVPacket *receive(AVCodecContext *ctx) {
    AVPacket *pkt = av_packet_alloc();
    if (pkt && avcodec_receive_packet(ctx, pkt) < 0) av_packet_free(&pkt);
    return pkt;
}

AVPacket *zy_video_receive(ZyVideo *v) {
    AVPacket *pkt = receive(v->ctx);
    if (pkt && !pkt->duration) pkt->duration = 1;
    return pkt;
}

void zy_audio_close(ZyAudio *a) {
    if (!a) return;
    av_frame_free(&a->frame);
    avcodec_free_context(&a->ctx);
    av_free(a);
}

ZyAudio *zy_audio_open(int64_t bitrate) {
    const AVCodec *codec = avcodec_find_encoder(AV_CODEC_ID_AAC);
    ZyAudio *a = av_mallocz(sizeof(*a));
    AVCodecContext *c = a->ctx = avcodec_alloc_context3(codec);
    c->sample_fmt = AV_SAMPLE_FMT_FLTP;
    c->sample_rate = 48000;
    c->time_base = (AVRational){1, 48000};
    c->bit_rate = bitrate;
    av_channel_layout_default(&c->ch_layout, 2);
    c->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    if (avcodec_open2(c, codec, NULL) < 0) goto fail;

    a->frame = av_frame_alloc();
    a->frame->format = c->sample_fmt;
    a->frame->sample_rate = c->sample_rate;
    a->frame->nb_samples = c->frame_size;
    av_channel_layout_copy(&a->frame->ch_layout, &c->ch_layout);
    if (av_frame_get_buffer(a->frame, 0) < 0) goto fail;
    return a;
fail:
    zy_audio_close(a);
    return NULL;
}

int zy_audio_send(ZyAudio *a, const float *stereo, int64_t pts) {
    if (!stereo) return avcodec_send_frame(a->ctx, NULL);
    int err = av_frame_make_writable(a->frame);
    if (err < 0) return err;
    float *left = (float *)a->frame->data[0];
    float *right = (float *)a->frame->data[1];
    for (int i = 0; i < a->frame->nb_samples; i++) {
        left[i] = stereo[i * 2];
        right[i] = stereo[i * 2 + 1];
    }
    a->frame->pts = pts;
    return avcodec_send_frame(a->ctx, a->frame);
}

AVPacket *zy_audio_receive(ZyAudio *a) {
    return receive(a->ctx);
}

static ZyParams *params_from(AVCodecContext *ctx) {
    ZyParams *p = av_mallocz(sizeof(*p));
    p->par = avcodec_parameters_alloc();
    avcodec_parameters_from_context(p->par, ctx);
    p->tb = ctx->time_base;
    return p;
}

ZyParams *zy_video_params(ZyVideo *v) {
    return params_from(v->ctx);
}

ZyParams *zy_audio_params(ZyAudio *a) {
    ZyParams *p = params_from(a->ctx);
    p->par->initial_padding = 0;
    return p;
}

void zy_params_free(ZyParams *p) {
    if (!p) return;
    avcodec_parameters_free(&p->par);
    av_free(p);
}

void zy_packet_free(AVPacket *pkt) {
    av_packet_free(&pkt);
}

int64_t zy_packet_pts(const AVPacket *pkt) {
    return pkt->pts;
}

int zy_packet_key(const AVPacket *pkt) {
    return pkt->flags & AV_PKT_FLAG_KEY;
}

const uint8_t *zy_packet_data(const AVPacket *pkt, int *size) {
    *size = pkt->size;
    return pkt->data;
}

static int mux_free(ZyMux *m, int err) {
    if (m->fmt) {
        if (m->fmt->pb) avio_closep(&m->fmt->pb);
        avformat_free_context(m->fmt);
    }
    av_free(m->tb);
    av_free(m);
    return err;
}

ZyMux *zy_mux_open(const char *path, const char *movflags, const ZyParams *const *params, const char *const *titles, int count) {
    ZyMux *m = av_mallocz(sizeof(*m));
    m->tb = av_calloc(count, sizeof(*m->tb));
    if (avformat_alloc_output_context2(&m->fmt, NULL, "mp4", path) < 0) goto fail;
    for (int i = 0; i < count; i++) {
        AVStream *st = avformat_new_stream(m->fmt, NULL);
        avcodec_parameters_copy(st->codecpar, params[i]->par);
        if (st->codecpar->codec_id == AV_CODEC_ID_HEVC) st->codecpar->codec_tag = MKTAG('h', 'v', 'c', '1');
        else st->codecpar->codec_tag = 0;
        st->time_base = m->tb[i] = params[i]->tb;
        if (st->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) {
            st->avg_frame_rate = av_inv_q(params[i]->tb);
            st->time_base = (AVRational){1, 90000};
        } else {
            st->disposition = i == 1 || count == 1 ? AV_DISPOSITION_DEFAULT : 0;
        }
        if (titles[i][0]) {
            av_dict_set(&st->metadata, "title", titles[i], 0);
            av_dict_set(&st->metadata, "handler_name", titles[i], 0);
        }
    }
    if (avio_open(&m->fmt->pb, path, AVIO_FLAG_WRITE) < 0) goto fail;
    AVDictionary *opts = NULL;
    av_dict_set(&opts, "movflags", movflags, 0);
    int err = avformat_write_header(m->fmt, &opts);
    av_dict_free(&opts);
    if (err < 0) goto fail;
    return m;
fail:
    mux_free(m, 0);
    return NULL;
}

static int live_interrupted(void *opaque) {
    ZyMux *m = opaque;
    return *m->stop || av_gettime_relative() > m->deadline;
}

ZyMux *zy_live_open(const char *server, const char *app, const char *key, const ZyParams *const *params, int count, const volatile uint8_t *stop, int *error) {
    ZyMux *m = av_mallocz(sizeof(*m));
    m->tb = av_calloc(count, sizeof(*m->tb));
    m->stop = stop;
    m->deadline = av_gettime_relative() + LIVE_CONNECT_TIME;
    AVDictionary *opts = NULL;
    int err = avformat_alloc_output_context2(&m->fmt, NULL, "flv", server);
    if (err < 0) goto fail;
    m->fmt->interrupt_callback = (AVIOInterruptCB){live_interrupted, m};
    for (int i = 0; i < count; i++) {
        AVStream *st = avformat_new_stream(m->fmt, NULL);
        avcodec_parameters_copy(st->codecpar, params[i]->par);
        st->codecpar->codec_tag = 0;
        st->time_base = m->tb[i] = params[i]->tb;
        if (st->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) st->avg_frame_rate = av_inv_q(params[i]->tb);
    }
    // app and key are passed separately because ffmpeg guesses wrong for some addresses
    av_dict_set(&opts, "rtmp_app", app, 0);
    av_dict_set(&opts, "rtmp_playpath", key, 0);
    av_dict_set(&opts, "tls_verify", "1", 0);
    err = avio_open2(&m->fmt->pb, server, AVIO_FLAG_WRITE, &m->fmt->interrupt_callback, &opts);
    av_dict_free(&opts);
    if (err < 0) goto fail;
    m->fmt->flags |= AVFMT_FLAG_FLUSH_PACKETS;
    av_dict_set(&opts, "flvflags", "no_duration_filesize", 0);
    err = avformat_write_header(m->fmt, &opts);
    av_dict_free(&opts);
    if (err < 0) goto fail;
    return m;
fail:
    *error = err;
    mux_free(m, 0);
    return NULL;
}

void zy_error_text(int error, char *text, int size) {
    av_strerror(error, text, size);
}

int zy_mux_write(ZyMux *m, int stream, const uint8_t *data, int size, int64_t pts, int64_t duration, int key) {
    if (m->stop) m->deadline = av_gettime_relative() + LIVE_WRITE_TIME;
    AVPacket *pkt = av_packet_alloc();
    int err = av_new_packet(pkt, size);
    if (err >= 0) {
        memcpy(pkt->data, data, size);
        pkt->stream_index = stream;
        pkt->pts = pkt->dts = pts;
        pkt->duration = duration;
        if (key) pkt->flags |= AV_PKT_FLAG_KEY;
        av_packet_rescale_ts(pkt, m->tb[stream], m->fmt->streams[stream]->time_base);
        err = av_interleaved_write_frame(m->fmt, pkt);
    }
    av_packet_free(&pkt);
    return err;
}

int zy_mux_close(ZyMux *m) {
    static const uint8_t go_on = 0;
    if (m->stop) {
        // the platform only ends the stream right away when it gets a proper goodbye
        m->stop = &go_on;
        m->deadline = av_gettime_relative() + LIVE_CLOSE_TIME;
    }
    return mux_free(m, av_write_trailer(m->fmt));
}

void zy_quiet(void) {
    av_log_set_level(AV_LOG_ERROR);
}

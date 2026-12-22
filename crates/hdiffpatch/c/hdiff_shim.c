#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "file_for_patch.h"
#include "dirDiffPatch/dir_patch/dir_patch.h"
#include "libHDiffPatch/HDiff/private_diff/limit_mem_diff/adler_roll.h"

/* Error codes mirrored in src/lib.rs */
#define DHP_OK                  0
#define DHP_ERR_IO              1
#define DHP_ERR_INVALID_PATH    2
#define DHP_ERR_PATH_NOT_ALLOW  3
#define DHP_ERR_UNSUPPORTED     4
#define DHP_ERR_CORRUPT         5
#define DHP_ERR_CANCELLED       6
#define DHP_ERR_INTERNAL        7

typedef int (*dhp_validate_path_fn)(void* ctx, const char* full_path, int is_dir);
typedef int (*dhp_is_cancelled_fn)(void* ctx);

/* Rust-backed zstd streaming decompression callbacks */
extern void* dhp_zstd_open(
    const hpatch_TStreamInput* code_stream,
    hpatch_StreamPos_t code_begin,
    hpatch_StreamPos_t code_end,
    hpatch_StreamPos_t data_size
);
extern int dhp_zstd_close(void* handle);
extern int dhp_zstd_decompress_part(
    void* handle,
    unsigned char* out_part_data,
    unsigned char* out_part_data_end
);

/* Called from Rust zstd handle to pull compressed input bytes */
hpatch_BOOL dhp_stream_read(
    const hpatch_TStreamInput* stream,
    hpatch_StreamPos_t read_from_pos,
    unsigned char* out_data,
    unsigned char* out_data_end
) {
    if (!stream || !stream->read) {
        return hpatch_FALSE;
    }
    return stream->read(stream, read_from_pos, out_data, out_data_end);
}

static void write_err(char* err_buf, size_t err_buf_len, const char* msg) {
    if (!err_buf || err_buf_len == 0) {
        return;
    }
    if (!msg) {
        err_buf[0] = '\0';
        return;
    }
    size_t len = strlen(msg);
    if (len >= err_buf_len) {
        len = err_buf_len - 1;
    }
    memcpy(err_buf, msg, len);
    err_buf[len] = '\0';
}

/* ---- fadler64 checksum plugin ---- */
static const char* dhp_fadler64_type(void) {
    return "fadler64";
}
static hpatch_size_t dhp_fadler64_byte_size(void) {
    return sizeof(hpatch_uint64_t);
}
static hpatch_checksumHandle dhp_fadler64_open(hpatch_TChecksum* plugin) {
    (void)plugin;
    return malloc(sizeof(hpatch_uint64_t));
}
static void dhp_fadler64_close(hpatch_TChecksum* plugin, hpatch_checksumHandle handle) {
    (void)plugin;
    if (handle) {
        free(handle);
    }
}
static void dhp_fadler64_begin(hpatch_checksumHandle handle) {
    hpatch_uint64_t* pv = (hpatch_uint64_t*)handle;
    *pv = fast_adler64_start(0, 0);
}
static void dhp_fadler64_append(
    hpatch_checksumHandle handle,
    const unsigned char* part_data,
    const unsigned char* part_data_end
) {
    hpatch_uint64_t* pv = (hpatch_uint64_t*)handle;
    *pv = fast_adler64_append(*pv, part_data, (size_t)(part_data_end - part_data));
}
static void dhp_fadler64_end(
    hpatch_checksumHandle handle,
    unsigned char* checksum,
    unsigned char* checksum_end
) {
    hpatch_uint64_t v = *(hpatch_uint64_t*)handle;
    size_t n = (size_t)(checksum_end - checksum);
    size_t i;
    for (i = 0; i < n && i < 8; ++i) {
        checksum[i] = (unsigned char)((v >> (i * 8)) & 0xFF);
    }
}

static hpatch_TChecksum g_fadler64_plugin = {
    dhp_fadler64_type,
    dhp_fadler64_byte_size,
    dhp_fadler64_open,
    dhp_fadler64_close,
    dhp_fadler64_begin,
    dhp_fadler64_append,
    dhp_fadler64_end
};

/* ---- Rust-backed zstd decompress plugin ---- */
static hpatch_BOOL dhp_dec_is_can_open(const char* compress_type) {
    return compress_type && strcmp(compress_type, "zstd") == 0;
}
static hpatch_decompressHandle dhp_dec_open(
    hpatch_TDecompress* plugin,
    hpatch_StreamPos_t data_size,
    const hpatch_TStreamInput* code_stream,
    hpatch_StreamPos_t code_begin,
    hpatch_StreamPos_t code_end
) {
    void* h = dhp_zstd_open(code_stream, code_begin, code_end, data_size);
    if (!h) {
        _hpatch_update_decError(plugin, hpatch_dec_open_error);
    }
    return h;
}
static hpatch_BOOL dhp_dec_close(
    hpatch_TDecompress* plugin,
    hpatch_decompressHandle handle
) {
    int ok = dhp_zstd_close(handle);
    if (!ok) {
        _hpatch_update_decError(plugin, hpatch_dec_close_error);
    }
    return ok ? hpatch_TRUE : hpatch_FALSE;
}
static hpatch_BOOL dhp_dec_part(
    hpatch_decompressHandle handle,
    unsigned char* out_part_data,
    unsigned char* out_part_data_end
) {
    return dhp_zstd_decompress_part(handle, out_part_data, out_part_data_end)
        ? hpatch_TRUE
        : hpatch_FALSE;
}

/* ---- Cancel-aware directory output listener ---- */
typedef struct DhpListenerState {
    void* ctx;
    dhp_is_cancelled_fn is_cancelled;
    int cancelled;
    hpatch_FileError_t file_error;
} DhpListenerState;

static hpatch_BOOL dhp_make_new_dir(IDirPatchListener* listener, const char* new_dir) {
    DhpListenerState* st = (DhpListenerState*)listener->listenerImport;
    if (st->is_cancelled && st->is_cancelled(st->ctx)) {
        st->cancelled = 1;
        return hpatch_FALSE;
    }
    if (!hpatch_makeNewDir(new_dir)) {
        _update_ferr(st->file_error);
        return hpatch_FALSE;
    }
    return hpatch_TRUE;
}

static hpatch_BOOL dhp_copy_same_file(
    IDirPatchListener* listener,
    const char* old_file_name,
    const char* new_file_name,
    hpatch_ICopyDataListener* copy_listener
) {
    DhpListenerState* st = (DhpListenerState*)listener->listenerImport;
    if (st->is_cancelled && st->is_cancelled(st->ctx)) {
        st->cancelled = 1;
        return hpatch_FALSE;
    }
    return TDirPatcher_copyFile(old_file_name, new_file_name, copy_listener, &st->file_error);
}

static hpatch_BOOL dhp_open_new_file(
    IDirPatchListener* listener,
    hpatch_TFileStreamOutput* out_cur_new_file,
    const char* new_file_name,
    hpatch_StreamPos_t new_file_size
) {
    DhpListenerState* st = (DhpListenerState*)listener->listenerImport;
    if (st->is_cancelled && st->is_cancelled(st->ctx)) {
        st->cancelled = 1;
        return hpatch_FALSE;
    }
    if (!hpatch_TFileStreamOutput_open(out_cur_new_file, new_file_name, new_file_size)) {
        set_ferr(st->file_error, out_cur_new_file->fileError);
        return hpatch_FALSE;
    }
    return hpatch_TRUE;
}

static hpatch_BOOL dhp_close_new_file(
    IDirPatchListener* listener,
    hpatch_TFileStreamOutput* cur_new_file
) {
    DhpListenerState* st = (DhpListenerState*)listener->listenerImport;
    hpatch_BOOL ok = hpatch_TFileStreamOutput_close(cur_new_file);
    mix_ferr(st->file_error, cur_new_file->fileError);
    return ok;
}

/* Cancel-aware write wrapper around new_dir_stream */
typedef struct DhpCancelOutStream {
    hpatch_TStreamOutput base;
    const hpatch_TStreamOutput* inner;
    DhpListenerState* st;
} DhpCancelOutStream;

static hpatch_BOOL dhp_cancel_write(
    const hpatch_TStreamOutput* stream,
    hpatch_StreamPos_t write_to_pos,
    const unsigned char* data,
    const unsigned char* data_end
) {
    const DhpCancelOutStream* self = (const DhpCancelOutStream*)stream;
    if (self->st->is_cancelled && self->st->is_cancelled(self->st->ctx)) {
        self->st->cancelled = 1;
        return hpatch_FALSE;
    }
    return self->inner->write(self->inner, write_to_pos, data, data_end);
}

/* Cancel-aware read wrapper around diff_file so TDirPatcher_checksum aborts promptly */
typedef struct DhpCancelInStream {
    hpatch_TStreamInput base;
    const hpatch_TStreamInput* inner;
    void* ctx;
    dhp_is_cancelled_fn is_cancelled;
    int cancelled;
} DhpCancelInStream;

static hpatch_BOOL dhp_cancel_read(
    const hpatch_TStreamInput* stream,
    hpatch_StreamPos_t read_from_pos,
    unsigned char* out_data,
    unsigned char* out_data_end
) {
    DhpCancelInStream* self = (DhpCancelInStream*)stream;
    if (self->is_cancelled && self->is_cancelled(self->ctx)) {
        self->cancelled = 1;
        return hpatch_FALSE;
    }
    return self->inner->read(self->inner, read_from_pos, out_data, out_data_end);
}

int dhp_apply_dir_patch(
    const char* diff_path,
    const char* old_dir,
    const char* new_dir,
    void* ctx,
    dhp_validate_path_fn validate_old_fn,
    dhp_validate_path_fn validate_new_fn,
    dhp_is_cancelled_fn is_cancelled_fn,
    char* err_buf,
    size_t err_buf_len
) {
    int rc = DHP_OK;
    hpatch_TFileStreamInput diff_file;
    TDirPatcher patcher;
    const TDirDiffInfo* dir_info = NULL;
    const hpatch_TStreamInput* old_ref_stream = NULL;
    const hpatch_TStreamOutput* new_dir_stream = NULL;
    unsigned char* temp_buf = NULL;
    const size_t temp_buf_size = 256 * 1024;
    char path_buf[hpatch_kPathMaxSize];
    hpatch_TDecompress zstd_plugin;
    DhpListenerState lst;
    IDirPatchListener listener;
    DhpCancelInStream cancel_in;
    DhpCancelOutStream cancel_out;
    hpatch_BOOL diff_opened = hpatch_FALSE;
    hpatch_BOOL patcher_opened = hpatch_FALSE;
    hpatch_BOOL old_stream_opened = hpatch_FALSE;
    hpatch_BOOL new_stream_opened = hpatch_FALSE;

    hpatch_TFileStreamInput_init(&diff_file);
    TDirPatcher_init(&patcher);
    memset(&zstd_plugin, 0, sizeof(zstd_plugin));
    zstd_plugin.is_can_open = dhp_dec_is_can_open;
    zstd_plugin.open = dhp_dec_open;
    zstd_plugin.close = dhp_dec_close;
    zstd_plugin.decompress_part = dhp_dec_part;
    zstd_plugin.reset_code = NULL;
    zstd_plugin.decError = hpatch_dec_ok;
    zstd_plugin.dec_threadNum = 1;

    memset(&lst, 0, sizeof(lst));
    lst.ctx = ctx;
    lst.is_cancelled = is_cancelled_fn;

    listener.listenerImport = &lst;
    listener.makeNewDir = dhp_make_new_dir;
    listener.copySameFile = dhp_copy_same_file;
    listener.openNewFile = dhp_open_new_file;
    listener.closeNewFile = dhp_close_new_file;

    if (is_cancelled_fn && is_cancelled_fn(ctx)) {
        write_err(err_buf, err_buf_len, "patch cancelled");
        return DHP_ERR_CANCELLED;
    }

    if (!hpatch_TFileStreamInput_open(&diff_file, diff_path)) {
        write_err(err_buf, err_buf_len, "failed to open diff file");
        return DHP_ERR_IO;
    }
    diff_opened = hpatch_TRUE;

    memset(&cancel_in, 0, sizeof(cancel_in));
    cancel_in.base = diff_file.base;
    cancel_in.base.read = dhp_cancel_read;
    cancel_in.inner = &diff_file.base;
    cancel_in.ctx = ctx;
    cancel_in.is_cancelled = is_cancelled_fn;

    if (!TDirPatcher_open(&patcher, &cancel_in.base, &dir_info) || !dir_info) {
        if (cancel_in.cancelled) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
        } else {
            write_err(err_buf, err_buf_len, "failed to parse dir diff header");
            rc = DHP_ERR_CORRUPT;
        }
        goto cleanup;
    }
    patcher_opened = hpatch_TRUE;

    if (!dir_info->isDirDiff) {
        write_err(err_buf, err_buf_len, "diff file is not an HDIFF19 dir diff");
        rc = DHP_ERR_UNSUPPORTED;
        goto cleanup;
    }
    if (strcmp(dir_info->checksumType, "fadler64") != 0) {
        write_err(err_buf, err_buf_len, "unsupported checksum type (expected fadler64)");
        rc = DHP_ERR_UNSUPPORTED;
        goto cleanup;
    }
    if (dir_info->hdiffInfo.compressType[0] != '\0'
        && strcmp(dir_info->hdiffInfo.compressType, "zstd") != 0) {
        write_err(err_buf, err_buf_len, "unsupported compress type (expected zstd)");
        rc = DHP_ERR_UNSUPPORTED;
        goto cleanup;
    }

    if (!TDirPatcher_loadDirData(&patcher, &zstd_plugin, old_dir, new_dir)) {
        write_err(err_buf, err_buf_len, "failed to load dir diff metadata");
        rc = DHP_ERR_CORRUPT;
        goto cleanup;
    }

    /* Populate _newDir counts before calling path-inspection getters prior to openNewDirAsStream */
    patcher._newDir.newPathCount = patcher.dirDiffHead.newPathCount;
    patcher._newDir.newRefFileCount = patcher.dirDiffHead.newRefFileCount;
    patcher._newDir.sameFilePairCount = patcher.dirDiffHead.sameFilePairCount;

    /* Validate every oldRef, samePair, and newPath against Rust allowlists BEFORE reading/writing */
    for (size_t i = 0; i < patcher.dirDiffHead.oldRefFileCount; ++i) {
        if (is_cancelled_fn && is_cancelled_fn(ctx)) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
            goto cleanup;
        }
        const char* p = TDirPatcher_getOldRefPathByRefIndex(&patcher, i, path_buf, path_buf + sizeof(path_buf));
        if (!p) {
            write_err(err_buf, err_buf_len, "invalid oldRef path in diff");
            rc = DHP_ERR_INVALID_PATH;
            goto cleanup;
        }
        int v = validate_old_fn(ctx, p, 0);
        if (v != DHP_OK) {
            write_err(err_buf, err_buf_len, "oldRef path rejected by allowlist");
            rc = v;
            goto cleanup;
        }
    }

    for (size_t i = 0; i < patcher.dirDiffHead.sameFilePairCount; ++i) {
        if (is_cancelled_fn && is_cancelled_fn(ctx)) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
            goto cleanup;
        }
        size_t old_idx = patcher._newDir.dataSamePairList[i].oldIndex;
        const char* p = TDirPatcher_getOldPathByIndex(&patcher, old_idx, path_buf, path_buf + sizeof(path_buf));
        if (!p) {
            write_err(err_buf, err_buf_len, "invalid samePair old path in diff");
            rc = DHP_ERR_INVALID_PATH;
            goto cleanup;
        }
        int v = validate_old_fn(ctx, p, 0);
        if (v != DHP_OK) {
            write_err(err_buf, err_buf_len, "samePair old path rejected by allowlist");
            rc = v;
            goto cleanup;
        }
    }

    for (size_t i = 0; i < patcher.dirDiffHead.newPathCount; ++i) {
        if (is_cancelled_fn && is_cancelled_fn(ctx)) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
            goto cleanup;
        }
        const char* p = TDirPatcher_getNewPathByIndex(&patcher, i, path_buf, path_buf + sizeof(path_buf));
        if (!p) {
            write_err(err_buf, err_buf_len, "invalid newPath in diff");
            rc = DHP_ERR_INVALID_PATH;
            goto cleanup;
        }
        size_t len = strlen(p);
        int is_dir = (len > 0 && p[len - 1] == '/') ? 1 : 0;
        int v = validate_new_fn(ctx, p, is_dir);
        if (v != DHP_OK) {
            write_err(err_buf, err_buf_len, "newPath rejected by allowlist");
            rc = v;
            goto cleanup;
        }
    }

    temp_buf = (unsigned char*)malloc(temp_buf_size);
    if (!temp_buf) {
        write_err(err_buf, err_buf_len, "out of memory allocating patch buffer");
        rc = DHP_ERR_INTERNAL;
        goto cleanup;
    }

    if (is_cancelled_fn && is_cancelled_fn(ctx)) {
        write_err(err_buf, err_buf_len, "patch cancelled");
        rc = DHP_ERR_CANCELLED;
        goto cleanup;
    }

    {
        TPatchChecksumSet cs;
        memset(&cs, 0, sizeof(cs));
        cs.checksumPlugin = &g_fadler64_plugin;
        cs.isCheck_oldRefData = (patcher.dirDiffHead.oldRefFileCount > 0) ? hpatch_TRUE : hpatch_FALSE;
        cs.isCheck_newRefData = hpatch_TRUE;
        cs.isCheck_copyFileData = hpatch_TRUE;
        cs.isCheck_diffData = hpatch_TRUE;
        if (!TDirPatcher_checksum(&patcher, &cs, temp_buf, temp_buf + temp_buf_size)) {
            if (cancel_in.cancelled || (is_cancelled_fn && is_cancelled_fn(ctx))) {
                write_err(err_buf, err_buf_len, "patch cancelled");
                rc = DHP_ERR_CANCELLED;
            } else if (TDirPatcher_isDiffDataChecksumError(&patcher)) {
                write_err(err_buf, err_buf_len, "diff data fadler64 checksum mismatch");
                rc = DHP_ERR_CORRUPT;
            } else {
                write_err(err_buf, err_buf_len, "failed to initialize fadler64 checksums");
                rc = DHP_ERR_CORRUPT;
            }
            goto cleanup;
        }
    }

    if (!TDirPatcher_openOldRefAsStream(&patcher, 32, &old_ref_stream) || !old_ref_stream) {
        write_err(err_buf, err_buf_len, "failed to open old reference stream");
        rc = DHP_ERR_IO;
        goto cleanup;
    }
    old_stream_opened = hpatch_TRUE;

    if (!TDirPatcher_openNewDirAsStream(&patcher, &listener, &new_dir_stream) || !new_dir_stream) {
        if (lst.cancelled) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
        } else {
            write_err(err_buf, err_buf_len, "failed to open new staging dir stream");
            rc = DHP_ERR_IO;
        }
        goto cleanup;
    }
    new_stream_opened = hpatch_TRUE;

    cancel_out.base = *new_dir_stream;
    cancel_out.base.write = dhp_cancel_write;
    cancel_out.inner = new_dir_stream;
    cancel_out.st = &lst;

    if (!TDirPatcher_patch(&patcher, &cancel_out.base, old_ref_stream, temp_buf, temp_buf + temp_buf_size, 1)) {
        if (lst.cancelled || cancel_in.cancelled) {
            write_err(err_buf, err_buf_len, "patch cancelled");
            rc = DHP_ERR_CANCELLED;
        } else if (TDirPatcher_isOldRefDataChecksumError(&patcher)) {
            write_err(err_buf, err_buf_len, "oldRef data fadler64 checksum mismatch");
            rc = DHP_ERR_CORRUPT;
        } else if (TDirPatcher_isNewRefDataChecksumError(&patcher) || TDirPatcher_isCopyDataChecksumError(&patcher)) {
            write_err(err_buf, err_buf_len, "new output fadler64 checksum mismatch");
            rc = DHP_ERR_CORRUPT;
        } else if (TDirPatcher_isDiffDataChecksumError(&patcher)) {
            write_err(err_buf, err_buf_len, "diff data fadler64 checksum mismatch");
            rc = DHP_ERR_CORRUPT;
        } else {
            write_err(err_buf, err_buf_len, "HDiffPatch apply failed");
            rc = DHP_ERR_CORRUPT;
        }
        goto cleanup;
    }

cleanup:
    if (new_stream_opened) {
        if (!TDirPatcher_closeNewDirStream(&patcher) && rc == DHP_OK) {
            write_err(err_buf, err_buf_len, "failed closing new staging dir stream");
            rc = DHP_ERR_IO;
        }
    }
    if (old_stream_opened) {
        TDirPatcher_closeOldRefStream(&patcher);
    }
    if (patcher_opened) {
        TDirPatcher_close(&patcher);
    }
    if (diff_opened) {
        hpatch_TFileStreamInput_close(&diff_file);
    }
    free(temp_buf);
    return rc;
}

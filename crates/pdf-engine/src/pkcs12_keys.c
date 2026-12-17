#include <limits.h>
#include <stddef.h>
#include <openssl/objects.h>
#include <openssl/pkcs12.h>
#include <openssl/pkcs7.h>
#include <openssl/cms.h>
#include <string.h>

#define MAX_SAFE_BAGS 65536U
#define MAX_SAFE_DEPTH 16U

static int count_private_keys(const STACK_OF(PKCS12_SAFEBAG) *bags,
                              unsigned int depth,
                              unsigned int *visited);

static int count_private_key_bag(const PKCS12_SAFEBAG *bag,
                                 unsigned int depth,
                                 unsigned int *visited) {
    if (bag == NULL || ++(*visited) > MAX_SAFE_BAGS) {
        return -1;
    }

    const int kind = PKCS12_SAFEBAG_get_nid(bag);
    if (kind == NID_keyBag || kind == NID_pkcs8ShroudedKeyBag) {
        return 1;
    }
    if (kind != NID_safeContentsBag) {
        return 0;
    }

    const STACK_OF(PKCS12_SAFEBAG) *nested =
        PKCS12_SAFEBAG_get0_safes(bag);
    return count_private_keys(nested, depth + 1, visited);
}

static int count_private_keys(const STACK_OF(PKCS12_SAFEBAG) *bags,
                              unsigned int depth,
                              unsigned int *visited) {
    if (bags == NULL || depth > MAX_SAFE_DEPTH) {
        return -1;
    }

    const int length = sk_PKCS12_SAFEBAG_num(bags);
    if (length < 0) {
        return -1;
    }

    int keys = 0;
    for (int i = 0; i < length; ++i) {
        const int found = count_private_key_bag(
            sk_PKCS12_SAFEBAG_value(bags, i), depth, visited);
        if (found < 0) {
            return -1;
        }
        keys += found;
        if (keys > 1) {
            return 2;
        }
    }
    return keys;
}

static STACK_OF(PKCS12_SAFEBAG) *unpack_safe_bags(PKCS7 *safe,
                                                  const char *password) {
    if (safe == NULL) {
        return NULL;
    }
    if (PKCS7_type_is_data(safe)) {
        return PKCS12_unpack_p7data(safe);
    }
    if (PKCS7_type_is_encrypted(safe)) {
        return PKCS12_unpack_p7encdata(safe, password, -1);
    }
    return NULL;
}

static int count_authsafe_private_keys(STACK_OF(PKCS7) *safes,
                                       const char *password) {
    const int safe_count = sk_PKCS7_num(safes);
    if (safe_count < 0 || safe_count > 4096) {
        return -1;
    }

    unsigned int visited = 0;
    int keys = 0;
    for (int i = 0; i < safe_count; ++i) {
        STACK_OF(PKCS12_SAFEBAG) *bags =
            unpack_safe_bags(sk_PKCS7_value(safes, i), password);
        if (bags == NULL) {
            return -1;
        }

        const int found = count_private_keys(bags, 0, &visited);
        sk_PKCS12_SAFEBAG_pop_free(bags, PKCS12_SAFEBAG_free);
        if (found < 0) {
            return -1;
        }
        keys += found;
        if (keys > 1) {
            return 2;
        }
    }
    return keys;
}

/* Return 0/1 for one key count, 2 for multiple keys, and -1 for malformed PFX. */
int pdfree_pkcs12_private_key_count(const unsigned char *der,
                                    size_t der_len,
                                    const char *password) {
    if (der == NULL || password == NULL || der_len == 0 || der_len > LONG_MAX) {
        return -1;
    }

    const unsigned char *cursor = der;
    PKCS12 *p12 = d2i_PKCS12(NULL, &cursor, (long)der_len);
    if (p12 == NULL || cursor != der + der_len) {
        PKCS12_free(p12);
        return -1;
    }

    STACK_OF(PKCS7) *safes = PKCS12_unpack_authsafes(p12);
    if (safes == NULL) {
        PKCS12_free(p12);
        return -1;
    }

    const int keys = count_authsafe_private_keys(safes, password);
    sk_PKCS7_pop_free(safes, PKCS7_free);
    PKCS12_free(p12);
    return keys;
}

static int copy_subject_common_name(X509 *signer,
                                    unsigned char *output,
                                    size_t output_len) {
    X509_NAME *subject = X509_get_subject_name(signer);
    if (subject == NULL) {
        return -1;
    }
    const int index = X509_NAME_get_index_by_NID(subject, NID_commonName, -1);
    if (index < 0) {
        return 0;
    }

    X509_NAME_ENTRY *entry = X509_NAME_get_entry(subject, index);
    unsigned char *utf8 = NULL;
    const int length = entry == NULL ? -1 : ASN1_STRING_to_UTF8(
                                                   &utf8,
                                                   X509_NAME_ENTRY_get_data(entry));
    if (length < 0) {
        OPENSSL_free(utf8);
        return -1;
    }
    if ((size_t)length > output_len) {
        OPENSSL_free(utf8);
        return -1;
    }
    if (length == 0) {
        OPENSSL_free(utf8);
        return 0;
    }
    memcpy(output, utf8, (size_t)length);
    OPENSSL_free(utf8);
    return length;
}

static int copy_cms_signer_common_name(CMS_ContentInfo *cms,
                                       unsigned char *output,
                                       size_t output_len) {
    STACK_OF(CMS_SignerInfo) *signer_infos = CMS_get0_SignerInfos(cms);
    STACK_OF(X509) *certificates = CMS_get1_certs(cms);
    if (signer_infos == NULL || sk_CMS_SignerInfo_num(signer_infos) != 1 ||
        certificates == NULL) {
        sk_X509_pop_free(certificates, X509_free);
        return -1;
    }

    CMS_SignerInfo *signer_info = sk_CMS_SignerInfo_value(signer_infos, 0);
    X509 *signer = NULL;
    int matches = 0;
    const int certificate_count = sk_X509_num(certificates);
    for (int i = 0; i < certificate_count; ++i) {
        X509 *candidate = sk_X509_value(certificates, i);
        if (candidate != NULL &&
            CMS_SignerInfo_cert_cmp(signer_info, candidate) == 0) {
            if (++matches == 1) {
                signer = candidate;
            } else {
                signer = NULL;
            }
        }
    }
    const int result = matches == 1
                           ? copy_subject_common_name(signer, output, output_len)
                           : -1;
    sk_X509_pop_free(certificates, X509_free);
    return result;
}

/* Return the verified CMS signer's first subject CN, or 0 if it has no CN. */
int pdfree_cms_signer_common_name(const unsigned char *der,
                                  size_t der_len,
                                  unsigned char *output,
                                  size_t output_len) {
    if (der == NULL || output == NULL || output_len == 0 || der_len == 0 ||
        der_len > LONG_MAX) {
        return -1;
    }

    const unsigned char *cursor = der;
    CMS_ContentInfo *cms = d2i_CMS_ContentInfo(NULL, &cursor, (long)der_len);
    if (cms == NULL || cursor != der + der_len) {
        CMS_ContentInfo_free(cms);
        return -1;
    }

    const int result = copy_cms_signer_common_name(cms, output, output_len);
    CMS_ContentInfo_free(cms);
    return result;
}

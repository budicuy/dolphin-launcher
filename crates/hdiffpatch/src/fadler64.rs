/// Exact lookup table matching HDiffPatch `adler_roll.c` (`__fast_adler64_table`).
const FAST_ADLER64_TABLE: [u32; 256] = [
    0xb5e6_a199, 0xe983_4671, 0x8c71_5a7f, 0x0914_fc22, 0x62ab_b5af, 0x9d31_fb39, 0x69f0_0344, 0xa3d3_c035,
    0x64db_3b1c, 0x399a_5b72, 0x959b_b01e, 0x0c03_6c4f, 0x344f_bc39, 0x4dc7_5b77, 0x25be_7198, 0x0ab0_26b3,
    0xbab2_d5e6, 0xe6a1_281e, 0x0eb1_3df7, 0x5334_6d23, 0x4343_7647, 0xb363_ede9, 0x5783_a9eb, 0xdea8_9be5,
    0x4a2e_1c06, 0x7b58_e553, 0xd397_9639, 0xc1fa_fc95, 0xb5ec_388c, 0xb0db_4075, 0xc573_fb3d, 0x4cde_0617,
    0x4b86_ee95, 0xd77e_db52, 0x1001_40c5, 0x6527_c8e8, 0x8b8e_01cb, 0x3bb6_faa9, 0x9f77_583e, 0xd119_25ac,
    0x8ae9_86f0, 0x5938_0e03, 0x3a9b_560b, 0xad9e_b601, 0x0f16_648e, 0x36b3_f894, 0xfe25_d3b7, 0x14a5_0768,
    0xaaed_25fd, 0x06cd_0894, 0x667a_bac1, 0x5833_a3c9, 0x92bf_d5cf, 0xd967_4e5e, 0x00b7_f263, 0xa36f_a10b,
    0x1233_8782, 0xcb11_edb6, 0xca15_bc13, 0xd10e_177f, 0x4c60_b16c, 0x7621_53c1, 0x0592_07f3, 0x6f8d_3213,
    0xef29_8d69, 0xdba6_f8b4, 0x1505_6856, 0x409f_8150, 0x3b76_09d6, 0xf15a_0a04, 0x53b2_fcc9, 0x8ad5_71be,
    0xa40d_cc34, 0xe127_ab04, 0xdd1a_7d81, 0xfe33_ae6b, 0x10e2_6f52, 0x4579_1ae1, 0x9208_538c, 0xc528_1840,
    0x444f_ee94, 0xa7b0_50a1, 0x0e05_3633, 0xaa15_9ddd, 0xc3c9_9a7b, 0x70e8_8e7a, 0x40f5_c699, 0x5627_f1ae,
    0x7c21_6685, 0x9055_0ccc, 0x5b56_5b88, 0x22ca_3af3, 0x3f5c_8372, 0x856d_11ad, 0xd749_378c, 0x70e5_fc79,
    0x0ad8_8005, 0x5fbe_a93e, 0x9119_cf5e, 0xb210_8f9f, 0xd069_b0e6, 0xd01b_096b, 0x3bbb_ef86, 0x9d2e_92ef,
    0x8b0b_3b0b, 0xd853_a1a8, 0x7773_f1f2, 0x3145_0766, 0x96ce_fd47, 0x935a_1c07, 0xb6f5_245a, 0x4d75_b877,
    0xc4e0_ae38, 0xf291_709d, 0x5d4a_7395, 0xeaf6_717b, 0x3530_13a2, 0x14ab_729d, 0x2056_0099, 0x8d2f_2776,
    0x7ce6_ccb9, 0x4832_d5cd, 0xd451_9fa3, 0x0cac_0dd3, 0x008b_a27d, 0x0360_ed98, 0x6fb2_f7c0, 0x12f6_b6ad,
    0x6948_23dd, 0x8244_1585, 0x2317_f193, 0x09aa_5ce1, 0x92df_fce9, 0x4a06_eddb, 0x8009_5313, 0x9561_3181,
    0x3a4b_5d4b, 0x2dd5_ab17, 0xb4ad_20be, 0xd429_7df4, 0x881c_b3c5, 0x6103_6b5e, 0x0d27_1952, 0x5ca6_be40,
    0x1c13_ed9a, 0xd1a3_9288, 0x85d5_c7ff, 0x76bd_0c57, 0x9005_95da, 0x8ee9_e2bc, 0xadea_eb12, 0x77b9_40bf,
    0x6589_001c, 0x1e1a_09de, 0x4c31_dc7f, 0x3bd3_72be, 0x86af_13eb, 0x3727_9e1b, 0x9329_fcc0, 0xb9e4_d0d0,
    0xd0d7_f7b6, 0x0080_0dd5, 0xa9cd_017f, 0xd9b4_9a97, 0xc6b9_318c, 0x107a_9974, 0x0e3d_65c5, 0x1e03_0a54,
    0x71a2_ae9a, 0x298d_b8ca, 0xdd7e_2ea6, 0x7c7e_43c4, 0x41d5_b0d5, 0x5f35_be61, 0xbc4a_4198, 0x33b4_3e0c,
    0xa0e2_1f24, 0xd2cf_b061, 0x6096_3539, 0x8c91_7984, 0xc86f_c710, 0x08f0_7c80, 0x044d_34fb, 0x1287_cd98,
    0xbebe_a104, 0xa0ae_ab0b, 0xb775_e218, 0xd75d_c20e, 0xc792_11cb, 0x88ca_b942, 0x19ca_a6e3, 0x69a0_32d1,
    0x3d9d_b18b, 0x3658_c36c, 0x8deb_277c, 0xaa2b_d1e8, 0xa6ea_28e4, 0xebd0_2f0c, 0x9de0_ccd9, 0x0d6e_8665,
    0xca02_8b95, 0x6818_9e89, 0x5b18_e944, 0xf4c6_54ee, 0x0382_4598, 0x26d7_a9ea, 0xbbb5_de59, 0xc6b2_6613,
    0x8815_2a10, 0x5abd_6d33, 0x8fb5_1b5c, 0x33a9_fe83, 0x8b82_720e, 0x4cc2_8094, 0x6687_f674, 0x5442_aac8,
    0x1369_f26f, 0x99f9_4f7d, 0x49dd_656e, 0xe3b5_bb25, 0xe9d7_524a, 0xceab_6332, 0xa8d4_17d5, 0x5e73_0186,
    0x3ff8_2ff0, 0x38cd_a2e2, 0x9da9_e9f2, 0xb1eb_6f6f, 0xe264_3584, 0xc3fe_12ad, 0x6a66_21ce, 0x1805_4b2e,
    0x880c_75bb, 0x55c7_25b1, 0xd6e2_26a9, 0x0474_7a86, 0x3ba4_42af, 0xde31_e4b6, 0x56b2_65b8, 0x90be_6f06,
    0xd491_b721, 0xe600_4b58, 0x7e73_7445, 0xb135_3152, 0x689b_ee09, 0xd9ae_2437, 0x1e41_60bc, 0x7618_28fc,
    0x9e29_0dc5, 0xdae6_bc72, 0xb64a_fb06, 0x5198_300d, 0x42d6_d3f1, 0x0800_7323, 0x8cf6_82e4, 0xa160_6c21,
];

/// Streaming `fadler64` hasher matching HDiffPatch's `fast_adler64`.
#[derive(Debug, Clone)]
pub(crate) struct FastAdler64 {
    adler: u32,
    sum: u32,
}

impl FastAdler64 {
    pub(crate) fn new() -> Self {
        Self { adler: 1, sum: 0 }
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        let mut adler = self.adler;
        let mut sum = self.sum;
        for &b in data {
            adler = adler.wrapping_add(FAST_ADLER64_TABLE[b as usize]);
            sum = sum.wrapping_add(adler);
        }
        self.adler = adler;
        self.sum = sum;
    }

    pub(crate) fn finish(&self) -> u64 {
        u64::from(self.adler) | (u64::from(self.sum) << 32)
    }

    #[allow(dead_code)]
    pub(crate) fn finish_le_bytes(&self) -> [u8; 8] {
        self.finish().to_le_bytes()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::PathBuf;

    use super::*;
    use crate::varint::{read_cstr_until, unpack_uint};

    #[test]
    fn fadler64_empty_is_one() {
        let h = FastAdler64::new();
        assert_eq!(h.finish(), 1);
        assert_eq!(h.finish_le_bytes(), 1u64.to_le_bytes());
    }

    #[test]
    fn fadler64_chunked_equals_single_pass() {
        let data: Vec<u8> = (0..1500usize).map(|i| ((i * 37 + 13) & 0xFF) as u8).collect();
        let mut single = FastAdler64::new();
        single.update(&data);

        let mut chunked = FastAdler64::new();
        let splits = [0usize, 1, 3, 7, 16, 128, 129, 300, 777, 1500];
        for w in splits.windows(2) {
            chunked.update(&data[w[0]..w[1]]);
        }
        assert_eq!(chunked.finish(), single.finish());
    }

    #[test]
    fn fadler64_known_fixture_vector() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("modify_1to1.krpdiff");
        let bytes = std::fs::read(path).unwrap();
        let mut cur = Cursor::new(&bytes);
        assert_eq!(read_cstr_until(&mut cur, b'&', 32).unwrap(), "HDIFF19");
        let _compress = read_cstr_until(&mut cur, b'&', 32).unwrap();
        assert_eq!(read_cstr_until(&mut cur, 0, 32).unwrap(), "fadler64");
        for _ in 0..19 {
            let _ = unpack_uint(&mut cur).unwrap();
        }
        let checksum_offset = cur.position() as usize;
        let expected_diff = u64::from_le_bytes(
            bytes[checksum_offset + 24..checksum_offset + 32]
                .try_into()
                .unwrap(),
        );
        let mut hasher = FastAdler64::new();
        hasher.update(&bytes[..checksum_offset + 24]);
        hasher.update(&bytes[checksum_offset + 32..]);
        assert_eq!(hasher.finish(), expected_diff);
    }
}

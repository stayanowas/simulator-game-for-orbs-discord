//! Écrit des fichiers .res pour le linker MSVC sans outil tiers.
//! Les entrées ont un en-tête de 32 octets et sont alignées sur 4 octets.
const RT_ICON: u16 = 3;
const RT_DIALOG: u16 = 5;
const RT_GROUP_ICON: u16 = 14;

#[derive(Default)]
pub struct Bundle(Vec<u8>);

fn words(target: &mut Vec<u8>, values: &[u16]) {
    target.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}
fn align(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}
impl Bundle {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    fn record(&mut self, kind: u16, id: u16, bytes: &[u8]) {
        align(&mut self.0);
        self.0
            .extend(u32::try_from(bytes.len()).unwrap().to_le_bytes());
        self.0.extend(32_u32.to_le_bytes());
        words(&mut self.0, &[0xffff, kind, 0xffff, id]);
        self.0.extend([0; 16]);
        self.0.extend(bytes);
        align(&mut self.0);
    }

    pub fn from_ico(ico: &[u8]) -> Self {
        assert_eq!(ico[..4], [0, 0, 1, 0]);
        let count = u16::from_le_bytes([ico[4], ico[5]]);
        assert!(count > 0);
        let mut group = ico[..6].to_owned();
        let mut bundle = Self::default();
        bundle.record(0, 0, &[]);
        // Dans le répertoire Windows, une référence numérique remplace
        // la position de chaque image du fichier ICO.
        let (entries, _) = ico[6..6 + 16 * count as usize].as_chunks::<16>();
        for (index, entry) in (1..=count).zip(entries) {
            let read =
                |offset| u32::from_le_bytes(entry[offset..offset + 4].try_into().unwrap()) as usize;
            let data = &ico[read(12)..][..read(8)];
            bundle.record(RT_ICON, index, data);
            group.extend(&entry[..12]);
            words(&mut group, &[index]);
        }
        bundle.record(RT_GROUP_ICON, 1, &group);
        bundle
    }

    pub fn add_dialog(&mut self) {
        // DLGTEMPLATE classique avec titre, menu système et bouton Réduire.
        let style = 0x00c0_0000u32 | 0x0008_0000 | 0x0002_0000 | 0x0800 | 0x0040;
        let mut dialog = style.to_le_bytes().to_vec();
        dialog.extend(0x0004_0000_u32.to_le_bytes()); // WS_EX_APPWINDOW
        const STATIC: u16 = 0x82;
        const BUTTON: u16 = 0x80;
        // Les numéros 100, 101 et 102 sont partagés avec session/dialog.rs.
        let fields = [
            (100, STATIC, 3u32, [12, 12, 24, 24]),
            (101, STATIC, 0x4080, [42, 10, 152, 14]),
            (102, STATIC, 0x80, [42, 25, 152, 13]),
            (1, BUTTON, 0x10001, [134, 46, 60, 17]),
        ];
        words(
            &mut dialog,
            &[fields.len() as u16, 0, 0, 206, 74, 0, 0, 0, 9],
        );
        dialog.extend("Segoe UI\0".encode_utf16().flat_map(u16::to_le_bytes));
        for (id, kind, style, rectangle) in fields {
            align(&mut dialog);
            dialog.extend((style | 0x5000_0000).to_le_bytes());
            dialog.extend([0; 4]);
            words(&mut dialog, &rectangle);
            words(&mut dialog, &[id, 0xffff, kind, 0, 0]);
        }
        self.record(RT_DIALOG, 1, &dialog);
    }
}

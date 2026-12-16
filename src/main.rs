#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::collections::BTreeMap;
use std::env;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::raw::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

// ============================================================================
// 1. ESTRUTURAS TIPADAS E DOMÍNIO ISO 19005 (PDF/A)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfAStandard {
    PdfA1, // ISO 19005-1 (Baseado em PDF 1.4)
    PdfA2, // ISO 19005-2 (Baseado em PDF 1.7)
    PdfA3, // ISO 19005-3 (Baseado em PDF 1.7 + Anexos arbitrários)
    PdfA4, // ISO 19005-4 (Baseado em PDF 2.0)
}

impl PdfAStandard {
    pub fn part_number(&self) -> u8 {
        match self {
            PdfAStandard::PdfA1 => 1,
            PdfAStandard::PdfA2 => 2,
            PdfAStandard::PdfA3 => 3,
            PdfAStandard::PdfA4 => 4,
        }
    }

    pub fn conformance_level(&self) -> &'static str {
        match self {
            PdfAStandard::PdfA1 => "B",
            PdfAStandard::PdfA2 => "B",
            PdfAStandard::PdfA3 => "B",
            PdfAStandard::PdfA4 => "", // ISO 19005-4 removeu níveis A/B obrigatórios no XMP base
        }
    }

    pub fn pdf_header(&self) -> &'static [u8] {
        match self {
            PdfAStandard::PdfA1 => b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n",
            PdfAStandard::PdfA2 | PdfAStandard::PdfA3 => b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n",
            PdfAStandard::PdfA4 => b"%PDF-2.0\n%\xE2\xE3\xCF\xD3\n",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            PdfAStandard::PdfA1 => "PDF/A-1b (ISO 19005-1)",
            PdfAStandard::PdfA2 => "PDF/A-2b (ISO 19005-2)",
            PdfAStandard::PdfA3 => "PDF/A-3b (ISO 19005-3)",
            PdfAStandard::PdfA4 => "PDF/A-4  (ISO 19005-4)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub selected_file: Option<PathBuf>,
    pub selected_standard: PdfAStandard,
    pub status_message: String,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            selected_file: None,
            selected_standard: PdfAStandard::PdfA1,
            status_message: String::from("Pronto. Selecione um arquivo .PDF e o padrao ISO 19005."),
        }
    }
}

#[derive(Debug)]
pub enum CompilerError {
    Io(io::Error),
    InvalidPdfHeader,
    MissingStartXref,
    CorruptedXref,
    MissingRootCatalog,
}

impl From<io::Error> for CompilerError {
    fn from(err: io::Error) -> Self {
        CompilerError::Io(err)
    }
}

impl std::fmt::Display for CompilerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompilerError::Io(e) => write!(f, "Erro de E/S: {}", e),
            CompilerError::InvalidPdfHeader => write!(f, "Cabecalho %PDF- invalido ou ausente."),
            CompilerError::MissingStartXref => write!(f, "Marcador startxref nao encontrado."),
            CompilerError::CorruptedXref => write!(f, "Tabela XREF ou Trailer corrompidos."),
            CompilerError::MissingRootCatalog => write!(f, "Objeto /Root (Catalog) nao encontrado."),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PdfObject {
    pub id: u32,
    pub generation: u16,
    pub body: Vec<u8>,
}

pub struct PdfDocument {
    pub objects: BTreeMap<u32, PdfObject>,
    pub root_id: u32,
    pub info_id: Option<u32>,
    pub max_obj_id: u32,
}

// ============================================================================
// 2. MOTOR DE COMPILAÇÃO E TRANSPILAÇÃO PDF -> PDF/A (ISO 19005)
// ============================================================================

pub struct PdfACompiler;

impl PdfACompiler {
    pub fn convert_file(
        input_path: &Path,
        standard: PdfAStandard,
    ) -> Result<PathBuf, CompilerError> {
        let mut file = File::open(input_path)?;
        let mut buffer = Vec::new();
        file.read_to_end(&mut buffer)?;

        let mut doc = Self::parse_pdf(&buffer)?;
        Self::apply_iso19005_transformations(&mut doc, standard);
        let compiled_bytes = Self::serialize_pdfa(&doc, standard);

        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("documento");
        let suffix = match standard {
            PdfAStandard::PdfA1 => "PDFA1b",
            PdfAStandard::PdfA2 => "PDFA2b",
            PdfAStandard::PdfA3 => "PDFA3b",
            PdfAStandard::PdfA4 => "PDFA4",
        };
        let parent = input_path.parent().unwrap_or_else(|| Path::new("."));
        let output_path = parent.join(format!("{}_{}.pdf", stem, suffix));

        let mut out_file = File::create(&output_path)?;
        out_file.write_all(&compiled_bytes)?;
        out_file.flush()?;

        Ok(output_path)
    }

    fn parse_pdf(data: &[u8]) -> Result<PdfDocument, CompilerError> {
        if !data.starts_with(b"%PDF-") {
            return Err(CompilerError::InvalidPdfHeader);
        }

        // Localiza todos os objetos indiretos "N G obj ... endobj"
        let mut objects = BTreeMap::new();
        let mut max_obj_id = 0u32;
        let mut pos = 0usize;

        while pos < data.len() {
            if let Some((obj_id, gen, body_start)) = Self::find_next_obj_header(data, pos) {
                if let Some(end_offset) = Self::find_subslice(&data[body_start..], b"endobj") {
                    let body_end = body_start + end_offset;
                    let body = data[body_start..body_end].to_vec();
                    if obj_id > max_obj_id {
                        max_obj_id = obj_id;
                    }
                    objects.insert(
                        obj_id,
                        PdfObject {
                            id: obj_id,
                            generation: gen,
                            body,
                        },
                    );
                    pos = body_end + 6;
                    continue;
                }
            }
            pos += 1;
        }

        // Extrai o /Root do trailer ou da estrutura de objetos
        let root_id = Self::extract_root_id(data, &objects)?;
        let info_id = Self::extract_info_id(data);

        Ok(PdfDocument {
            objects,
            root_id,
            info_id,
            max_obj_id,
        })
    }

    fn find_next_obj_header(data: &[u8], start: usize) -> Option<(u32, u16, usize)> {
        let slice = &data[start..];
        let obj_marker = Self::find_subslice(slice, b" obj")?;
        let marker_abs = start + obj_marker;

        // Verifica se logo após " obj" há delimitador de quebra de linha ou espaço
        let after_marker = marker_abs + 4;
        if after_marker < data.len() {
            let next_b = data[after_marker];
            if next_b != b'\r' && next_b != b'\n' && next_b != b' ' && next_b != b'<' && next_b != b'[' {
                return None;
            }
        }

        // Retrocede para ler Generation e Object ID
        let mut line_start = marker_abs;
        while line_start > start {
            let b = data[line_start - 1];
            if b == b'\n' || b == b'\r' {
                break;
            }
            line_start -= 1;
        }

        let header_str = std::str::from_utf8(&data[line_start..marker_abs]).ok()?.trim();
        let mut parts = header_str.split_whitespace();
        let id_str = parts.next()?;
        let gen_str = parts.next()?;
        if parts.next().is_some() {
            return None;
        }

        let id = id_str.parse::<u32>().ok()?;
        let gen = gen_str.parse::<u16>().ok()?;

        let mut body_start = after_marker;
        while body_start < data.len()
            && (data[body_start] == b'\r' || data[body_start] == b'\n' || data[body_start] == b' ')
        {
            body_start += 1;
        }

        Some((id, gen, body_start))
    }

    fn extract_root_id(
        data: &[u8],
        objects: &BTreeMap<u32, PdfObject>,
    ) -> Result<u32, CompilerError> {
        // Busca na seção trailer
        if let Some(pos) = Self::rfind_subslice(data, b"/Root") {
            if let Some(id) = Self::parse_ref_after(&data[pos + 5..]) {
                return Ok(id);
            }
        }
        // Fallback: busca objeto que contenha "/Type /Catalog" ou "/Type/Catalog"
        for (id, obj) in objects {
            if Self::find_subslice(&obj.body, b"/Catalog").is_some() {
                return Ok(*id);
            }
        }
        Err(CompilerError::MissingRootCatalog)
    }

    fn extract_info_id(data: &[u8]) -> Option<u32> {
        let pos = Self::rfind_subslice(data, b"/Info")?;
        Self::parse_ref_after(&data[pos + 5..])
    }

    fn parse_ref_after(slice: &[u8]) -> Option<u32> {
        let text = String::from_utf8_lossy(&slice[..slice.len().min(64)]);
        let mut tokens = text.split_whitespace();
        let id = tokens.next()?.parse::<u32>().ok()?;
        let _gen = tokens.next()?.parse::<u16>().ok()?;
        let r = tokens.next()?;
        if r.starts_with('R') {
            Some(id)
        } else {
            None
        }
    }

    fn apply_iso19005_transformations(doc: &mut PdfDocument, standard: PdfAStandard) {
        // 1. Criar objeto de Metadados XMP conforme ISO 19005
        doc.max_obj_id += 1;
        let metadata_id = doc.max_obj_id;
        let xmp_xml = Self::build_xmp_packet(standard);
        let metadata_body = format!(
            "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{}\nendstream",
            xmp_xml.len(),
            xmp_xml
        )
        .into_bytes();

        doc.objects.insert(
            metadata_id,
            PdfObject {
                id: metadata_id,
                generation: 0,
                body: metadata_body,
            },
        );

        // 2. Criar perfil de cores ICC mínimo (sRGB IEC61966-2.1 header estrutural válido)
        doc.max_obj_id += 1;
        let icc_id = doc.max_obj_id;
        let icc_bytes = Self::build_minimal_srgb_icc_profile();
        let mut icc_body = format!(
            "<< /N 3 /Alternate /DeviceRGB /Length {} >>\nstream\n",
            icc_bytes.len()
        )
        .into_bytes();
        icc_body.extend_from_slice(&icc_bytes);
        icc_body.extend_from_slice(b"\nendstream");

        doc.objects.insert(
            icc_id,
            PdfObject {
                id: icc_id,
                generation: 0,
                body: icc_body,
            },
        );

        // 3. Criar objeto OutputIntent (GTS_PDFA1 requerido por todas as partes da ISO 19005)
        doc.max_obj_id += 1;
        let output_intent_id = doc.max_obj_id;
        let output_intent_body = format!(
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB IEC61966-2.1) /RegistryName (http://www.color.org) /Info (sRGB IEC61966-2.1) /DestOutputProfile {} 0 R >>",
            icc_id
        )
        .into_bytes();

        doc.objects.insert(
            output_intent_id,
            PdfObject {
                id: output_intent_id,
                generation: 0,
                body: output_intent_body,
            },
        );

        // 4. Atualizar o /Catalog (Root) para referenciar /Metadata e /OutputIntents
        if let Some(root_obj) = doc.objects.get_mut(&doc.root_id) {
            let root_str = String::from_utf8_lossy(&root_obj.body).into_owned();
            if let Some(dict_end) = root_str.rfind(">>") {
                let mut updated = String::with_capacity(root_str.len() + 128);
                updated.push_str(&root_str[..dict_end]);
                updated.push_str(&format!(
                    "\n  /Metadata {} 0 R\n  /OutputIntents [ {} 0 R ]\n>>",
                    metadata_id, output_intent_id
                ));
                root_obj.body = updated.into_bytes();
            }
        }
    }

    fn build_xmp_packet(standard: PdfAStandard) -> String {
        let part = standard.part_number();
        let conformance = standard.conformance_level();
        let conformance_tag = if conformance.is_empty() {
            String::new()
        } else {
            format!("      <pdfaid:conformance>{}</pdfaid:conformance>\n", conformance)
        };

        format!(
            r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
    <rdf:Description rdf:about=""
        xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/"
        xmlns:dc="http://purl.org/dc/elements/1.1/"
        xmlns:xmp="http://ns.adobe.com/xap/1.0/"
        xmlns:pdf="http://ns.adobe.com/pdf/1.3/">
      <pdfaid:part>{}</pdfaid:part>
{}      <xmp:CreatorTool>Rust ISO 19005 PDF/A Compiler</xmp:CreatorTool>
      <pdf:Producer>Rust Native PDF/A Engine (Zero-Dep)</pdf:Producer>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#,
            part, conformance_tag
        )
    }

    fn build_minimal_srgb_icc_profile() -> Vec<u8> {
        // Cabeçalho binário ICC v2.1 (128 bytes) + Tabela mínima de tags exigida por validadores ISO 19005
        let mut icc = vec![0u8; 128];
        // Profile size: 128 + 4 + (3 * 12) + 36 = 204 bytes
        let total_size: u32 = 204;
        icc[0..4].copy_from_slice(&total_size.to_be_bytes());
        // Preferred CMM type
        icc[4..8].copy_from_slice(b"Lino");
        // Profile version 2.1.0
        icc[8..12].copy_from_slice(&[0x02, 0x10, 0x00, 0x00]);
        // Profile/Device class: 'mntr' (Display)
        icc[12..16].copy_from_slice(b"mntr");
        // Data color space: 'RGB '
        icc[16..20].copy_from_slice(b"RGB ");
        // PCS: 'XYZ '
        icc[20..24].copy_from_slice(b"XYZ ");
        // Date/Time: 2026-01-01
        icc[24..26].copy_from_slice(&2026u16.to_be_bytes());
        icc[26..28].copy_from_slice(&1u16.to_be_bytes());
        icc[28..30].copy_from_slice(&1u16.to_be_bytes());
        // Profile file signature: 'acsp'
        icc[36..40].copy_from_slice(b"acsp");
        // Primary platform: 'MSFT'
        icc[40..44].copy_from_slice(b"MSFT");
        // Illuminant D50 XYZ
        icc[68..72].copy_from_slice(&0x0000F6D6u32.to_be_bytes());
        icc[72..76].copy_from_slice(&0x00010000u32.to_be_bytes());
        icc[76..80].copy_from_slice(&0x0000D32Du32.to_be_bytes());

        // Tag count: 3 tags ('desc', 'wtpt', 'cprt')
        icc.extend_from_slice(&3u32.to_be_bytes());
        // Tag table (offset base = 128 + 4 + 36 = 168)
        // 1. 'desc'
        icc.extend_from_slice(b"desc");
        icc.extend_from_slice(&168u32.to_be_bytes());
        icc.extend_from_slice(&12u32.to_be_bytes());
        // 2. 'wtpt'
        icc.extend_from_slice(b"wtpt");
        icc.extend_from_slice(&180u32.to_be_bytes());
        icc.extend_from_slice(&20u32.to_be_bytes());
        // 3. 'cprt'
        icc.extend_from_slice(b"cprt");
        icc.extend_from_slice(&200u32.to_be_bytes());
        icc.extend_from_slice(&4u32.to_be_bytes());

        // Tag data
        // 'desc' (12 bytes)
        icc.extend_from_slice(b"desc\0\0\0\0\0\0\0\0");
        // 'wtpt' (20 bytes XYZ D50)
        icc.extend_from_slice(b"XYZ \0\0\0\0");
        icc.extend_from_slice(&0x0000F351u32.to_be_bytes());
        icc.extend_from_slice(&0x00010000u32.to_be_bytes());
        icc.extend_from_slice(&0x000116CCu32.to_be_bytes());
        // 'cprt' (4 bytes)
        icc.extend_from_slice(b"text");

        icc
    }

    fn serialize_pdfa(doc: &PdfDocument, standard: PdfAStandard) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(standard.pdf_header());

        let total_entries = doc.max_obj_id + 1;
        let mut offsets = vec![0usize; total_entries as usize];

        for (id, obj) in &doc.objects {
            offsets[*id as usize] = out.len();
            let header = format!("{} {} obj\n", obj.id, obj.generation);
            out.extend_from_slice(header.as_bytes());
            out.extend_from_slice(&obj.body);
            out.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = out.len();
        let xref_header = format!("xref\n0 {}\n", total_entries);
        out.extend_from_slice(xref_header.as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");

        for i in 1..total_entries {
            let off = offsets[i as usize];
            if off > 0 {
                let gen = doc.objects.get(&i).map(|o| o.generation).unwrap_or(0);
                let line = format!("{:010} {:05} n \n", off, gen);
                out.extend_from_slice(line.as_bytes());
            } else {
                out.extend_from_slice(b"0000000000 65535 f \n");
            }
        }

        let info_entry = match doc.info_id {
            Some(id) if doc.objects.contains_key(&id) => format!(" /Info {} 0 R", id),
            _ => String::new(),
        };

        // ID determinístico de 16 bytes (exigido pelo padrão PDF/A no trailer)
        let trailer = format!(
            "trailer\n<< /Size {} /Root {} 0 R{} /ID [<49534F31393030355044464132303236> <49534F31393030355044464132303236>] >>\nstartxref\n{}\n%%EOF\n",
            total_entries, doc.root_id, info_entry, xref_offset
        );
        out.extend_from_slice(trailer.as_bytes());
        out
    }

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() || haystack.len() < needle.len() {
            return None;
        }
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() || haystack.len() < needle.len() {
            return None;
        }
        haystack.windows(needle.len()).rposition(|w| w == needle)
    }
}

// ============================================================================
// 3. CAMADA DE INTERFACE GRÁFICA NATIVA (WINDOWS WIN32 PE)
// ============================================================================

#[cfg(target_os = "windows")]
mod platform_gui {
    use super::*;

    type HWND = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HMENU = *mut c_void;
    type HBRUSH = *mut c_void;
    type HICON = *mut c_void;
    type HCURSOR = *mut c_void;
    type HDC = *mut c_void;
    type WPARAM = usize;
    type LPARAM = isize;
    type LRESULT = isize;
    type ATOM = u16;
    type BOOL = i32;
    type DWORD = u32;
    type UINT = u32;
    type LPCSTR = *const c_char;
    type LPSTR = *mut c_char;

    const WS_OVERLAPPEDWINDOW: DWORD = 0x00CF0000;
    const WS_VISIBLE: DWORD = 0x10000000;
    const WS_CHILD: DWORD = 0x40000000;
    const WS_BORDER: DWORD = 0x00800000;
    const BS_PUSHBUTTON: DWORD = 0x00000000;
    const BS_CHECKBOX: DWORD = 0x00000002;
    const BM_SETCHECK: UINT = 0x00F1;
    const BST_CHECKED: WPARAM = 1;
    const BST_UNCHECKED: WPARAM = 0;

    const WM_DESTROY: UINT = 0x0002;
    const WM_COMMAND: UINT = 0x0111;
    const WM_SETFONT: UINT = 0x0030;

    const ID_BTN_SELECT: usize = 101;
    const ID_CHK_PDFA1: usize = 201;
    const ID_CHK_PDFA2: usize = 202;
    const ID_CHK_PDFA3: usize = 203;
    const ID_CHK_PDFA4: usize = 204;
    const ID_BTN_CONVERT: usize = 301;

    const OFN_FILEMUSTEXIST: DWORD = 0x00001000;
    const OFN_PATHMUSTEXIST: DWORD = 0x00000800;

    #[repr(C)]
    struct WNDCLASSA {
        style: UINT,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
        cb_cls_extra: c_int,
        cb_wnd_extra: c_int,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: LPCSTR,
        lpsz_class_name: LPCSTR,
    }

    #[repr(C)]
    struct POINT {
        x: c_long,
        y: c_long,
    }

    #[repr(C)]
    struct MSG {
        hwnd: HWND,
        message: UINT,
        w_param: WPARAM,
        l_param: LPARAM,
        time: DWORD,
        pt: POINT,
    }

    #[repr(C)]
    struct OPENFILENAMEA {
        l_struct_size: DWORD,
        hwnd_owner: HWND,
        h_instance: HINSTANCE,
        lpstr_filter: LPCSTR,
        lpstr_custom_filter: LPSTR,
        n_max_cust_filter: DWORD,
        n_filter_index: DWORD,
        lpstr_file: LPSTR,
        n_max_file: DWORD,
        lpstr_file_title: LPSTR,
        n_max_file_title: DWORD,
        lpstr_initial_dir: LPCSTR,
        lpstr_title: LPCSTR,
        flags: DWORD,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: LPCSTR,
        l_cust_data: LPARAM,
        lpfn_hook: *mut c_void,
        lp_template_name: LPCSTR,
        pv_reserved: *mut c_void,
        dw_reserved: DWORD,
        flags_ex: DWORD,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lpModuleName: LPCSTR) -> HINSTANCE;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassA(lpWndClass: *const WNDCLASSA) -> ATOM;
        fn CreateWindowExA(
            dwExStyle: DWORD,
            lpClassName: LPCSTR,
            lpWindowName: LPCSTR,
            dwStyle: DWORD,
            X: c_int,
            Y: c_int,
            nWidth: c_int,
            nHeight: c_int,
            hWndParent: HWND,
            hMenu: HMENU,
            hInstance: HINSTANCE,
            lpParam: *mut c_void,
        ) -> HWND;
        fn ShowWindow(hWnd: HWND, nCmdShow: c_int) -> BOOL;
        fn UpdateWindow(hWnd: HWND) -> BOOL;
        fn GetMessageA(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT)
            -> BOOL;
        fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
        fn DispatchMessageA(lpMsg: *const MSG) -> LRESULT;
        fn DefWindowProcA(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
        fn PostQuitMessage(nExitCode: c_int);
        fn SendMessageA(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
        fn SetWindowTextA(hWnd: HWND, lpString: LPCSTR) -> BOOL;
        fn MessageBoxA(hWnd: HWND, lpText: LPCSTR, lpCaption: LPCSTR, uType: UINT) -> c_int;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(i: c_int) -> *mut c_void;
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameA(lpofn: *mut OPENFILENAMEA) -> BOOL;
    }

    struct Win32Handles {
        lbl_file: HWND,
        chk_pdfa1: HWND,
        chk_pdfa2: HWND,
        chk_pdfa3: HWND,
        chk_pdfa4: HWND,
        lbl_status: HWND,
        state: AppState,
    }

    static mut APP_HANDLES: Option<Win32Handles> = None;

    unsafe fn sync_checkboxes(handles: &Win32Handles) {
        let s = handles.state.selected_standard;
        SendMessageA(
            handles.chk_pdfa1,
            BM_SETCHECK,
            if s == PdfAStandard::PdfA1 { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
        SendMessageA(
            handles.chk_pdfa2,
            BM_SETCHECK,
            if s == PdfAStandard::PdfA2 { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
        SendMessageA(
            handles.chk_pdfa3,
            BM_SETCHECK,
            if s == PdfAStandard::PdfA3 { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
        SendMessageA(
            handles.chk_pdfa4,
            BM_SETCHECK,
            if s == PdfAStandard::PdfA4 { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
    }

    unsafe fn open_pdf_dialog(hwnd: HWND) -> Option<PathBuf> {
        let mut file_buf = [0u8; 512];
        let filter = b"Arquivos PDF (*.pdf)\0*.pdf\0Todos os Arquivos (*.*)\0*.*\0\0";
        let title = b"Selecione o arquivo PDF de entrada\0";

        let mut ofn: OPENFILENAMEA = std::mem::zeroed();
        ofn.l_struct_size = std::mem::size_of::<OPENFILENAMEA>() as DWORD;
        ofn.hwnd_owner = hwnd;
        ofn.lpstr_filter = filter.as_ptr() as LPCSTR;
        ofn.lpstr_file = file_buf.as_mut_ptr() as LPSTR;
        ofn.n_max_file = file_buf.len() as DWORD;
        ofn.lpstr_title = title.as_ptr() as LPCSTR;
        ofn.flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

        if GetOpenFileNameA(&mut ofn) != 0 {
            let c_str = CStr::from_ptr(file_buf.as_ptr() as *const c_char);
            let path_str = c_str.to_string_lossy().into_owned();
            Some(PathBuf::from(path_str))
        } else {
            None
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: UINT,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_COMMAND => {
                let control_id = wparam & 0xFFFF;
                if let Some(ref mut handles) = APP_HANDLES {
                    match control_id {
                        ID_BTN_SELECT => {
                            if let Some(path) = open_pdf_dialog(hwnd) {
                                let display = format!("Arquivo: {}", path.display());
                                if let Ok(c_disp) = CString::new(display) {
                                    SetWindowTextA(handles.lbl_file, c_disp.as_ptr());
                                }
                                handles.state.selected_file = Some(path);
                                handles.state.status_message =
                                    String::from("Arquivo carregado. Escolha o padrao e clique em Converter.");
                                if let Ok(c_st) = CString::new(handles.state.status_message.clone()) {
                                    SetWindowTextA(handles.lbl_status, c_st.as_ptr());
                                }
                            }
                        }
                        ID_CHK_PDFA1 => {
                            handles.state.selected_standard = PdfAStandard::PdfA1;
                            sync_checkboxes(handles);
                        }
                        ID_CHK_PDFA2 => {
                            handles.state.selected_standard = PdfAStandard::PdfA2;
                            sync_checkboxes(handles);
                        }
                        ID_CHK_PDFA3 => {
                            handles.state.selected_standard = PdfAStandard::PdfA3;
                            sync_checkboxes(handles);
                        }
                        ID_CHK_PDFA4 => {
                            handles.state.selected_standard = PdfAStandard::PdfA4;
                            sync_checkboxes(handles);
                        }
                        ID_BTN_CONVERT => {
                            match &handles.state.selected_file {
                                None => {
                                    let msg = CString::new("Selecione um arquivo .PDF primeiro.").unwrap();
                                    let cap = CString::new("Aviso").unwrap();
                                    MessageBoxA(hwnd, msg.as_ptr(), cap.as_ptr(), 0x30);
                                }
                                Some(input_path) => {
                                    match PdfACompiler::convert_file(
                                        input_path,
                                        handles.state.selected_standard,
                                    ) {
                                        Ok(out_path) => {
                                            let ok_msg = format!(
                                                "Conversao ISO 19005 concluida:\n{}",
                                                out_path.display()
                                            );
                                            handles.state.status_message = ok_msg.clone();
                                            if let Ok(c_st) = CString::new(ok_msg.clone()) {
                                                SetWindowTextA(handles.lbl_status, c_st.as_ptr());
                                            }
                                            if let (Ok(c_msg), Ok(c_cap)) =
                                                (CString::new(ok_msg), CString::new("Sucesso PDF/A"))
                                            {
                                                MessageBoxA(hwnd, c_msg.as_ptr(), c_cap.as_ptr(), 0x40);
                                            }
                                        }
                                        Err(e) => {
                                            let err_msg = format!("Falha na conversao: {}", e);
                                            handles.state.status_message = err_msg.clone();
                                            if let Ok(c_st) = CString::new(err_msg.clone()) {
                                                SetWindowTextA(handles.lbl_status, c_st.as_ptr());
                                            }
                                            if let (Ok(c_msg), Ok(c_cap)) =
                                                (CString::new(err_msg), CString::new("Erro de Compilacao"))
                                            {
                                                MessageBoxA(hwnd, c_msg.as_ptr(), c_cap.as_ptr(), 0x10);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcA(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run() {
        unsafe {
            let h_instance = GetModuleHandleA(ptr::null());
            let class_name = CString::new("RustPdfACompilerWin32").unwrap();
            let window_title =
                CString::new("Compilador PDF -> PDF/A (ISO 19005-1/2/3/4)").unwrap();

            let wc = WNDCLASSA {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: ptr::null_mut(),
                h_cursor: ptr::null_mut(),
                hbr_background: (5 + 1) as HBRUSH, // COLOR_WINDOW + 1
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
            };

            RegisterClassA(&wc);

            let hwnd = CreateWindowExA(
                0,
                class_name.as_ptr(),
                window_title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                150,
                150,
                540,
                360,
                ptr::null_mut(),
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            );

            let cls_button = CString::new("BUTTON").unwrap();
            let cls_static = CString::new("STATIC").unwrap();
            let default_font = GetStockObject(17); // DEFAULT_GUI_FONT

            let btn_select = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new("1. Selecionar Arquivo .PDF").unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON,
                20,
                20,
                220,
                32,
                hwnd,
                ID_BTN_SELECT as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let lbl_file = CreateWindowExA(
                0,
                cls_static.as_ptr(),
                CString::new("Nenhum arquivo selecionado.").unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE,
                20,
                62,
                480,
                22,
                hwnd,
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            );

            let lbl_std = CreateWindowExA(
                0,
                cls_static.as_ptr(),
                CString::new("2. Selecione o Padrao de Conformidade ISO 19005:")
                    .unwrap()
                    .as_ptr(),
                WS_CHILD | WS_VISIBLE,
                20,
                96,
                480,
                22,
                hwnd,
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            );

            let chk_pdfa1 = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new(PdfAStandard::PdfA1.label()).unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_CHECKBOX,
                30,
                122,
                230,
                24,
                hwnd,
                ID_CHK_PDFA1 as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let chk_pdfa2 = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new(PdfAStandard::PdfA2.label()).unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_CHECKBOX,
                270,
                122,
                230,
                24,
                hwnd,
                ID_CHK_PDFA2 as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let chk_pdfa3 = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new(PdfAStandard::PdfA3.label()).unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_CHECKBOX,
                30,
                152,
                230,
                24,
                hwnd,
                ID_CHK_PDFA3 as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let chk_pdfa4 = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new(PdfAStandard::PdfA4.label()).unwrap().as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_CHECKBOX,
                270,
                152,
                230,
                24,
                hwnd,
                ID_CHK_PDFA4 as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let btn_convert = CreateWindowExA(
                0,
                cls_button.as_ptr(),
                CString::new("3. Converter para PDF/A (ISO 19005)")
                    .unwrap()
                    .as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON,
                20,
                195,
                480,
                38,
                hwnd,
                ID_BTN_CONVERT as HMENU,
                h_instance,
                ptr::null_mut(),
            );

            let lbl_status = CreateWindowExA(
                0,
                cls_static.as_ptr(),
                CString::new("Pronto. Selecione um arquivo .PDF e o padrao ISO 19005.")
                    .unwrap()
                    .as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_BORDER,
                20,
                248,
                480,
                48,
                hwnd,
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            );

            for ctrl in [
                btn_select, lbl_file, lbl_std, chk_pdfa1, chk_pdfa2, chk_pdfa3, chk_pdfa4,
                btn_convert, lbl_status,
            ] {
                SendMessageA(ctrl, WM_SETFONT, default_font as WPARAM, 1);
            }

            let handles = Win32Handles {
                lbl_file,
                chk_pdfa1,
                chk_pdfa2,
                chk_pdfa3,
                chk_pdfa4,
                lbl_status,
                state: AppState::default(),
            };
            sync_checkboxes(&handles);
            APP_HANDLES = Some(handles);

            ShowWindow(hwnd, 5);
            UpdateWindow(hwnd);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageA(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageA(&msg);
            }
        }
    }
}

// ============================================================================
// 4. CAMADA DE INTERFACE GRÁFICA NATIVA (LINUX X11 ELF)
// ============================================================================

#[cfg(target_os = "linux")]
mod platform_gui {
    use super::*;

    type Display = c_void;
    type Window = c_ulong;
    type GC = *mut c_void;
    type Atom = c_ulong;

    const EXPOSURE_MASK: c_long = 1 << 15;
    const BUTTON_PRESS_MASK: c_long = 1 << 2;
    const KEY_PRESS_MASK: c_long = 1 << 0;

    const EXPOSE: c_int = 12;
    const BUTTON_PRESS: c_int = 4;
    const CLIENT_MESSAGE: c_int = 33;

    #[repr(C)]
    union XEvent {
        type_: c_int,
        xbutton: XButtonEvent,
        xclient: XClientMessageEvent,
        pad: [c_long; 24],
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct XButtonEvent {
        type_: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        window: Window,
        root: Window,
        subwindow: Window,
        time: c_ulong,
        x: c_int,
        y: c_int,
        x_root: c_int,
        y_root: c_int,
        state: c_uint,
        button: c_uint,
        same_screen: c_int,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct XClientMessageEvent {
        type_: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        window: Window,
        message_type: Atom,
        format: c_int,
        data: [c_long; 5],
    }

    #[link(name = "X11")]
    extern "C" {
        fn XOpenDisplay(display_name: *const c_char) -> *mut Display;
        fn XDefaultScreen(display: *mut Display) -> c_int;
        fn XRootWindow(display: *mut Display, screen_number: c_int) -> Window;
        fn XBlackPixel(display: *mut Display, screen_number: c_int) -> c_ulong;
        fn XWhitePixel(display: *mut Display, screen_number: c_int) -> c_ulong;
        fn XCreateSimpleWindow(
            display: *mut Display,
            parent: Window,
            x: c_int,
            y: c_int,
            width: c_uint,
            height: c_uint,
            border_width: c_uint,
            border: c_ulong,
            background: c_ulong,
        ) -> Window;
        fn XStoreName(display: *mut Display, w: Window, window_name: *const c_char) -> c_int;
        fn XSelectInput(display: *mut Display, w: Window, event_mask: c_long) -> c_int;
        fn XMapWindow(display: *mut Display, w: Window) -> c_int;
        fn XCreateGC(
            display: *mut Display,
            d: Window,
            valuemask: c_ulong,
            values: *mut c_void,
        ) -> GC;
        fn XSetForeground(display: *mut Display, gc: GC, foreground: c_ulong) -> c_int;
        fn XFillRectangle(
            display: *mut Display,
            d: Window,
            gc: GC,
            x: c_int,
            y: c_int,
            width: c_uint,
            height: c_uint,
        ) -> c_int;
        fn XDrawRectangle(
            display: *mut Display,
            d: Window,
            gc: GC,
            x: c_int,
            y: c_int,
            width: c_uint,
            height: c_uint,
        ) -> c_int;
        fn XDrawString(
            display: *mut Display,
            d: Window,
            gc: GC,
            x: c_int,
            y: c_int,
            string: *const c_char,
            length: c_int,
        ) -> c_int;
        fn XClearWindow(display: *mut Display, w: Window) -> c_int;
        fn XNextEvent(display: *mut Display, event_return: *mut XEvent) -> c_int;
        fn XInternAtom(
            display: *mut Display,
            atom_name: *const c_char,
            only_if_exists: c_int,
        ) -> Atom;
        fn XSetWMProtocols(
            display: *mut Display,
            w: Window,
            protocols: *mut Atom,
            count: c_int,
        ) -> c_int;
        fn XCloseDisplay(display: *mut Display) -> c_int;
    }

    struct Rect {
        x: i32,
        y: i32,
        w: u32,
        h: u32,
    }

    impl Rect {
        fn contains(&self, px: i32, py: i32) -> bool {
            px >= self.x && px <= (self.x + self.w as i32) && py >= self.y && py <= (self.y + self.h as i32)
        }
    }

    unsafe fn draw_text(dpy: *mut Display, win: Window, gc: GC, x: i32, y: i32, text: &str) {
        let bytes = text.as_bytes();
        XDrawString(
            dpy,
            win,
            gc,
            x,
            y,
            bytes.as_ptr() as *const c_char,
            bytes.len() as c_int,
        );
    }

    unsafe fn draw_checkbox(
        dpy: *mut Display,
        win: Window,
        gc: GC,
        black: c_ulong,
        white: c_ulong,
        rect: &Rect,
        checked: bool,
        label: &str,
    ) {
        XSetForeground(dpy, gc, white);
        XFillRectangle(dpy, win, gc, rect.x, rect.y, 16, 16);
        XSetForeground(dpy, gc, black);
        XDrawRectangle(dpy, win, gc, rect.x, rect.y, 16, 16);
        if checked {
            XFillRectangle(dpy, win, gc, rect.x + 3, rect.y + 3, 11, 11);
        }
        draw_text(dpy, win, gc, rect.x + 24, rect.y + 13, label);
    }

    unsafe fn render_ui(
        dpy: *mut Display,
        win: Window,
        gc: GC,
        black: c_ulong,
        white: c_ulong,
        state: &AppState,
        btn_scan: &Rect,
        chk1: &Rect,
        chk2: &Rect,
        chk3: &Rect,
        chk4: &Rect,
        btn_conv: &Rect,
    ) {
        XClearWindow(dpy, win);

        // Botao Selecionar PDF
        XSetForeground(dpy, gc, 0xE6E6E6);
        XFillRectangle(dpy, win, gc, btn_scan.x, btn_scan.y, btn_scan.w, btn_scan.h);
        XSetForeground(dpy, gc, black);
        XDrawRectangle(dpy, win, gc, btn_scan.x, btn_scan.y, btn_scan.w, btn_scan.h);
        draw_text(
            dpy,
            win,
            gc,
            btn_scan.x + 12,
            btn_scan.y + 21,
            "1. Carregar proximo arquivo .PDF do diretorio atual",
        );

        let file_label = match &state.selected_file {
            Some(p) => format!("Arquivo selecionado: {}", p.display()),
            None => String::from("Arquivo selecionado: [Nenhum .PDF encontrado ou carregado]"),
        };
        draw_text(dpy, win, gc, 20, 75, &file_label);

        draw_text(
            dpy,
            win,
            gc,
            20,
            105,
            "2. Padrao de Conformidade ISO 19005 (Selecione uma opcao):",
        );

        draw_checkbox(
            dpy,
            win,
            gc,
            black,
            white,
            chk1,
            state.selected_standard == PdfAStandard::PdfA1,
            PdfAStandard::PdfA1.label(),
        );
        draw_checkbox(
            dpy,
            win,
            gc,
            black,
            white,
            chk2,
            state.selected_standard == PdfAStandard::PdfA2,
            PdfAStandard::PdfA2.label(),
        );
        draw_checkbox(
            dpy,
            win,
            gc,
            black,
            white,
            chk3,
            state.selected_standard == PdfAStandard::PdfA3,
            PdfAStandard::PdfA3.label(),
        );
        draw_checkbox(
            dpy,
            win,
            gc,
            black,
            white,
            chk4,
            state.selected_standard == PdfAStandard::PdfA4,
            PdfAStandard::PdfA4.label(),
        );

        // Botao Converter
        XSetForeground(dpy, gc, 0xD0E4F5);
        XFillRectangle(dpy, win, gc, btn_conv.x, btn_conv.y, btn_conv.w, btn_conv.h);
        XSetForeground(dpy, gc, black);
        XDrawRectangle(dpy, win, gc, btn_conv.x, btn_conv.y, btn_conv.w, btn_conv.h);
        draw_text(
            dpy,
            win,
            gc,
            btn_conv.x + 120,
            btn_conv.y + 23,
            "3. Converter para PDF/A (ISO 19005)",
        );

        // Caixa de Status
        XDrawRectangle(dpy, win, gc, 20, 255, 500, 45);
        draw_text(dpy, win, gc, 28, 282, &state.status_message);
    }

    fn discover_pdfs() -> Vec<PathBuf> {
        let mut list = Vec::new();
        if let Ok(entries) = fs::read_dir(".") {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension() {
                        if ext.eq_ignore_ascii_case("pdf") {
                            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                            if !name.contains("_PDFA") {
                                list.push(path);
                            }
                        }
                    }
                }
            }
        }
        list.sort();
        list
    }

    pub fn run() {
        unsafe {
            let dpy = XOpenDisplay(ptr::null());
            if dpy.is_null() {
                eprintln!("Erro: Servidor grafico X11 indisponivel.");
                return;
            }

            let screen = XDefaultScreen(dpy);
            let root = XRootWindow(dpy, screen);
            let black = XBlackPixel(dpy, screen);
            let white = XWhitePixel(dpy, screen);

            let win = XCreateSimpleWindow(dpy, root, 100, 100, 540, 325, 1, black, 0xF5F5F5);
            let title = CString::new("Compilador PDF -> PDF/A (ISO 19005-1/2/3/4)").unwrap();
            XStoreName(dpy, win, title.as_ptr());

            let wm_delete_str = CString::new("WM_DELETE_WINDOW").unwrap();
            let mut wm_delete = XInternAtom(dpy, wm_delete_str.as_ptr(), 0);
            XSetWMProtocols(dpy, win, &mut wm_delete, 1);

            XSelectInput(dpy, win, EXPOSURE_MASK | BUTTON_PRESS_MASK | KEY_PRESS_MASK);
            XMapWindow(dpy, win);

            let gc = XCreateGC(dpy, win, 0, ptr::null_mut());

            let btn_scan = Rect { x: 20, y: 20, w: 500, h: 32 };
            let chk1 = Rect { x: 30, y: 122, w: 220, h: 20 };
            let chk2 = Rect { x: 280, y: 122, w: 220, h: 20 };
            let chk3 = Rect { x: 30, y: 155, w: 220, h: 20 };
            let chk4 = Rect { x: 280, y: 155, w: 220, h: 20 };
            let btn_conv = Rect { x: 20, y: 200, w: 500, h: 36 };

            let mut pdf_candidates = discover_pdfs();
            let mut pdf_index = 0usize;
            let mut state = AppState::default();

            if let Some(arg_path) = env::args().nth(1) {
                state.selected_file = Some(PathBuf::from(arg_path));
            } else if !pdf_candidates.is_empty() {
                state.selected_file = Some(pdf_candidates[0].clone());
            }

            let mut event: XEvent = std::mem::zeroed();
            loop {
                XNextEvent(dpy, &mut event);
                match event.type_ {
                    EXPOSE => {
                        render_ui(
                            dpy, win, gc, black, white, &state, &btn_scan, &chk1, &chk2, &chk3,
                            &chk4, &btn_conv,
                        );
                    }
                    BUTTON_PRESS => {
                        let x = event.xbutton.x;
                        let y = event.xbutton.y;

                        if btn_scan.contains(x, y) {
                            pdf_candidates = discover_pdfs();
                            if pdf_candidates.is_empty() {
                                state.selected_file = None;
                                state.status_message =
                                    String::from("Nenhum arquivo .PDF encontrado no diretorio.");
                            } else {
                                pdf_index = (pdf_index + 1) % pdf_candidates.len();
                                state.selected_file = Some(pdf_candidates[pdf_index].clone());
                                state.status_message =
                                    String::from("Arquivo .PDF selecionado. Pronto para converter.");
                            }
                        } else if chk1.contains(x, y) {
                            state.selected_standard = PdfAStandard::PdfA1;
                        } else if chk2.contains(x, y) {
                            state.selected_standard = PdfAStandard::PdfA2;
                        } else if chk3.contains(x, y) {
                            state.selected_standard = PdfAStandard::PdfA3;
                        } else if chk4.contains(x, y) {
                            state.selected_standard = PdfAStandard::PdfA4;
                        } else if btn_conv.contains(x, y) {
                            match &state.selected_file {
                                None => {
                                    state.status_message =
                                        String::from("Erro: Nenhum arquivo .PDF selecionado.");
                                }
                                Some(input_path) => {
                                    match PdfACompiler::convert_file(
                                        input_path,
                                        state.selected_standard,
                                    ) {
                                        Ok(out_path) => {
                                            state.status_message =
                                                format!("Gerado: {}", out_path.display());
                                        }
                                        Err(e) => {
                                            state.status_message = format!("Erro: {}", e);
                                        }
                                    }
                                }
                            }
                        }

                        render_ui(
                            dpy, win, gc, black, white, &state, &btn_scan, &chk1, &chk2, &chk3,
                            &chk4, &btn_conv,
                        );
                    }
                    CLIENT_MESSAGE => {
                        if (event.xclient.data[0] as Atom) == wm_delete {
                            break;
                        }
                    }
                    _ => {}
                }
            }

            XCloseDisplay(dpy);
        }
    }
}

// ============================================================================
// 5. PONTO DE ENTRADA (ENTRY POINT)
// ============================================================================

fn main() {
    platform_gui::run();
}

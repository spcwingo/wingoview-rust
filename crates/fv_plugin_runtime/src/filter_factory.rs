//! Filter Factory p-code Virtual Machine.
//!
//! Interprets the stack-based p-code from Adobe Filter Factory 8BF plugins.
//! The VM executes per-pixel operations using the native helper functions
//! from this crate (FixMul, trig, rect, etc.).

// use crate::rect::MacRect;
// use crate::scalar::Num2Comp;
use std::collections::HashMap;

/// Filter Factory p-code VM.
#[allow(clippy::upper_case_acronyms)]
pub struct Ffvm {
    /// Function table: name -> function index
    #[allow(dead_code)]
    functions: HashMap<String, u16>,
    /// Operation table: name -> (flags, x86_code)
    operations: HashMap<String, Operation>,
    /// Parameter definitions
    #[allow(dead_code)]
    parameters: Vec<Parameter>,
    /// Symbol table: name -> register index
    symbols: HashMap<String, u16>,
    /// Stack for computation
    stack: Vec<f32>,
    /// Register file (for variables r, g, b, a, x, y, etc.)
    registers: [f32; 256],
    /// Image dimensions
    width: u16,
    height: u16,
    /// Current pixel coordinates
    x: u16,
    y: u16,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Operation {
    pub flags: u16,
    pub code: Vec<u8>, // x86 machine code (not directly executable on non-x86)
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Parameter {
    pub handle: u16,
    pub min: i16,
    pub max: i16,
    pub default: i16,
    pub name: String,
}

#[allow(dead_code)]
impl Ffvm {
    /// Create a new VM from Filter Factory resources.
    pub fn new(
        func_data: &[u8],
        oper_data: &[u8],
        parm_data: &[u8],
        synm_data: &[u8],
    ) -> Result<Self, String> {
        let functions = Self::parse_func(func_data)?;
        let operations = Self::parse_oper(oper_data)?;
        let parameters = Self::parse_parm(parm_data)?;
        let symbols = Self::parse_synm(synm_data)?;

        Ok(Self {
            functions,
            operations,
            parameters,
            symbols,
            stack: Vec::with_capacity(256),
            registers: [0.0; 256],
            width: 0,
            height: 0,
            x: 0,
            y: 0,
        })
    }

    /// Parse FUNC resource: UTF-16LE, 12-byte entries (6 chars each).
    fn parse_func(data: &[u8]) -> Result<HashMap<String, u16>, String> {
        let mut map = HashMap::new();
        let text = String::from_utf16(
            &data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()
        ).map_err(|e| format!("FUNC UTF-16 decode error: {}", e))?;

        // Split into 6-char entries
        for (idx, chunk) in text.chars().collect::<Vec<_>>().chunks(6).enumerate() {
            let name: String = chunk.iter().collect::<String>().trim_end_matches('\0').to_string();
            if !name.is_empty() {
                map.insert(name, idx as u16);
            }
        }
        Ok(map)
    }

    /// Parse OPER resource: null-terminated name, u16 flags, u16 code_len, code bytes.
    fn parse_oper(data: &[u8]) -> Result<HashMap<String, Operation>, String> {
        let mut map = HashMap::new();
        let mut i = 0;
        while i < data.len() {
            // Find null-terminated name
            let start = i;
            while i < data.len() && data[i] != 0 { i += 1; }
            if i == start { break; }
            let name = String::from_utf8_lossy(&data[start..i]).to_string();
            i += 1; // skip null terminator
            if i + 4 > data.len() { break; }
            let flags = u16::from_le_bytes([data[i], data[i+1]]);
            i += 2;
            let code_len = u16::from_le_bytes([data[i], data[i+1]]) as usize;
            i += 2;
            if code_len > data.len() - i { break; }
            let code = data[i..i+code_len].to_vec();
            i += code_len;
            map.insert(name, Operation { flags, code });
        }
        Ok(map)
    }

    /// Parse PARM resource: binary parameter definitions.
    fn parse_parm(data: &[u8]) -> Result<Vec<Parameter>, String> {
        if data.len() < 8 {
            return Err("PARM too short".into());
        }
        let handle = u16::from_le_bytes([data[0], data[1]]);
        let min = i16::from_le_bytes([data[2], data[3]]);
        let max = i16::from_le_bytes([data[4], data[5]]);
        let default = i16::from_le_bytes([data[6], data[7]]);

        let mut params = vec![Parameter {
            handle, min, max, default, name: String::new(),
        }];

        // Parse remaining as null-terminated strings (parameter names)
        let mut i = 8;
        while i < data.len() {
            let start = i;
            while i < data.len() && data[i] != 0 { i += 1; }
            if i > start {
                let name = String::from_utf8_lossy(&data[start..i]).to_string();
                if let Some(p) = params.last_mut() {
                    p.name = name;
                }
            }
            while i < data.len() && data[i] == 0 { i += 1; }
        }
        Ok(params)
    }

    /// Parse SYNM resource: UTF-16LE symbol names (12-byte entries).
    fn parse_synm(data: &[u8]) -> Result<HashMap<String, u16>, String> {
        let mut map = HashMap::new();
        let text = String::from_utf16(
            &data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()
        ).map_err(|e| format!("SYNM UTF-16 decode error: {}", e))?;

        for (idx, chunk) in text.chars().collect::<Vec<_>>().chunks(6).enumerate() {
            let name: String = chunk.iter().collect::<String>().trim_end_matches('\0').to_string();
            if !name.is_empty() {
                map.insert(name, idx as u16);
            }
        }
        Ok(map)
    }

    /// Initialize VM for a new image.
    pub fn begin_image(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        self.stack.clear();
        self.registers = [0.0; 256];
    }

    /// Set current pixel coordinates.
    pub fn set_pixel(&mut self, x: u16, y: u16) {
        self.x = x;
        self.y = y;
        // Preload common registers
        self.reg_write("x", x as f32);
        self.reg_write("y", y as f32);
        self.reg_write("X", self.width as f32);
        self.reg_write("Y", self.height as f32);
    }

    /// Read a register by symbol name.
    pub fn reg_read(&self, name: &str) -> f32 {
        if let Some(&idx) = self.symbols.get(name) {
            self.registers[idx as usize]
        } else {
            0.0
        }
    }

    /// Write a register by symbol name.
    pub fn reg_write(&mut self, name: &str, value: f32) {
        if let Some(&idx) = self.symbols.get(name) {
            self.registers[idx as usize] = value;
        }
    }

    /// Push value onto stack.
    pub fn push(&mut self, value: f32) {
        self.stack.push(value);
    }

    /// Pop value from stack.
    pub fn pop(&mut self) -> f32 {
        self.stack.pop().unwrap_or(0.0)
    }

    /// Execute a Filter Factory function by name.
    pub fn execute_function(&mut self, name: &str) -> Result<(), String> {
        match name {
            // Arithmetic
            "add" => { let b = self.pop(); let a = self.pop(); self.push(a + b); }
            "sub" => { let b = self.pop(); let a = self.pop(); self.push(a - b); }
            "dif" => { let b = self.pop(); let a = self.pop(); self.push((a - b).abs()); }
            "mul" => { let b = self.pop(); let a = self.pop(); self.push(a * b); }
            "div" => { let b = self.pop(); let a = self.pop(); self.push(if b != 0.0 { a / b } else { 0.0 }); }
            "abs" => { let a = self.pop(); self.push(a.abs()); }
            "min" => { let b = self.pop(); let a = self.pop(); self.push(a.min(b)); }
            "max" => { let b = self.pop(); let a = self.pop(); self.push(a.max(b)); }

            // Trigonometric
            "sin" => { let a = self.pop(); self.push(a.sin()); }
            "cos" => { let a = self.pop(); self.push(a.cos()); }
            "tan" => { let a = self.pop(); self.push(a.tan()); }
            "atn" | "atan" => { let a = self.pop(); self.push(a.atan()); }

            // Other math
            "sqr" => { let a = self.pop(); self.push(a * a); }
            "sqrt" => { let a = self.pop(); self.push(if a >= 0.0 { a.sqrt() } else { 0.0 }); }
            "rnd" => { let a = self.pop(); self.push(rand::random::<f32>() * a); }
            "rst" => { let a = self.pop(); self.push((a * 255.0).round() / 255.0); }
            "ctl" => { let a = self.pop(); self.push(a.clamp(0.0, 255.0)); }

            // Channel access
            "r" | "g" | "b" | "a" | "c" | "i" | "u" | "v" => {
                let val = self.reg_read(name);
                self.push(val);
            }

            // Coordinate access
            "x" | "y" | "X" | "Y" => {
                let val = self.reg_read(name);
                self.push(val);
            }

            // Value/constant
            "val" => { let a = self.pop(); self.push(a); }

            // Pixel source/destination
            "src" => { self.push(self.reg_read("src")); }
            "dst" | "cnv" => { self.push(self.reg_read("dst")); }
            "map" => { let b = self.pop(); let a = self.pop(); self.push(a + b); } // placeholder

            // Color space conversions
            "c2d" => { /* RGB->HSV placeholder */ }
            "d2c" => { /* HSV->RGB placeholder */ }
            "r2x" | "r2y" => { /* placeholder */ }

            // Put pixel
            "put" => { let _ = self.pop(); let a = self.pop(); self.reg_write("dst", a); }

            // Min/max tracking
            "xmin" | "ymin" | "zmin" | "rmin" | "tmin" => { /* tracking */ }
            "xmax" | "ymax" | "zmax" | "rmax" | "tmax" => { /* tracking */ }
            "total" => { /* frame counter */ }

            _ => {
                // Check if it's a built-in operation
                if self.operations.contains_key(name) {
                    // x86 code - would need JIT or interpreter
                    return Err(format!("Operation '{}' requires x86 emulation", name));
                }
                return Err(format!("Unknown function: {}", name));
            }
        }
        Ok(())
    }

    /// Process one pixel through the Filter Factory script.
    /// This is a placeholder - real implementation would parse and execute p-code.
    pub fn process_pixel(&mut self, r: f32, g: f32, b: f32, a: f32) -> (f32, f32, f32, f32) {
        // Initialize registers for this pixel
        self.reg_write("r", r);
        self.reg_write("g", g);
        self.reg_write("b", b);
        self.reg_write("a", a);
        self.reg_write("c", (r + g + b) / 3.0); // intensity
        // i, u, v - placeholder for other color spaces

        // Execute the filter script (simplified)
        // Real implementation would parse p-code bytecode
        (r, g, b, a)
    }
}

/// Entry point for Filter Factory plugins.
/// Called by the host for each pixel (or scanline).
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn FilterFactoryEntry(
    image_data: *mut u8,
    width: u16,
    height: u16,
    func_data: *const u8,
    func_len: u32,
    oper_data: *const u8,
    oper_len: u32,
    parm_data: *const u8,
    parm_len: u32,
    synm_data: *const u8,
    synm_len: u32,
) -> i32 {
    if image_data.is_null() || func_data.is_null() || oper_data.is_null() || parm_data.is_null() || synm_data.is_null() {
        return -1;
    }

    let func_slice = unsafe { std::slice::from_raw_parts(func_data, func_len as usize) };
    let oper_slice = unsafe { std::slice::from_raw_parts(oper_data, oper_len as usize) };
    let parm_slice = unsafe { std::slice::from_raw_parts(parm_data, parm_len as usize) };
    let synm_slice = unsafe { std::slice::from_raw_parts(synm_data, synm_len as usize) };

    let mut vm = match Ffvm::new(func_slice, oper_slice, parm_slice, synm_slice) {
        Ok(vm) => vm,
        Err(_) => return -2,
    };

    vm.begin_image(width, height);

    // Process each pixel
    let pixels = unsafe { std::slice::from_raw_parts_mut(image_data, width as usize * height as usize * 4) };
    for y in 0..height {
        for x in 0..width {
            vm.set_pixel(x, y);
            let idx = (y as usize * width as usize + x as usize) * 4;
            let r = pixels[idx] as f32;
            let g = pixels[idx + 1] as f32;
            let b = pixels[idx + 2] as f32;
            let a = pixels[idx + 3] as f32;

            let (nr, ng, nb, na) = vm.process_pixel(r, g, b, a);
            pixels[idx] = nr.clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = ng.clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = nb.clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = na.clamp(0.0, 255.0) as u8;
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_func() {
        // FUNC entries are 6 UTF-16 chars (12 bytes) each
        // "rg" + 4 nulls = 6 chars = "rg\0\0\0\0"
        let data = b"r\x00g\x00\x00\x00\x00\x00\x00\x00";
        let result = Ffvm::parse_func(data).unwrap();
        assert!(result.contains_key("rg"));
    }

    #[test]
    fn test_parse_oper() {
        // null-terminated "error", flags=3, code_len=0
        let data = b"error\x00\x03\x00\x00\x00";
        let result = Ffvm::parse_oper(data).unwrap();
        assert!(result.contains_key("error"));
    }

    #[test]
    fn test_parse_synm() {
        let data = b"r\x00m\x00a\x00x\x00\x00\x00";
        let result = Ffvm::parse_synm(data).unwrap();
        assert!(result.contains_key("rmax"));
    }

    #[test]
    fn test_vm_basic_arithmetic() {
        let func = b"";
        let oper = b"";
        let parm = b"\x00\x00\x00\x00\x00\x00\x00\x00";
        let synm = b"x\x00\x00\x00\x00\x00y\x00\x00\x00\x00\x00r\x00\x00\x00\x00\x00g\x00\x00\x00\x00\x00b\x00\x00\x00\x00\x00";
        let mut vm = Ffvm::new(func, oper, parm, synm).unwrap();

        vm.push(10.0);
        vm.push(5.0);
        vm.execute_function("add").unwrap();
        assert_eq!(vm.pop(), 15.0);

        vm.push(10.0);
        vm.push(5.0);
        vm.execute_function("sub").unwrap();
        assert_eq!(vm.pop(), 5.0);

        vm.push(10.0);
        vm.push(5.0);
        vm.execute_function("mul").unwrap();
        assert_eq!(vm.pop(), 50.0);

        vm.push(-5.0);
        vm.execute_function("abs").unwrap();
        assert_eq!(vm.pop(), 5.0);
    }

    #[test]
    fn test_ff_vm_with_extracted_scripts() {
        use std::fs;
        
        // Load the extracted scripts
        let func_hex = fs::read_to_string("/home/jonathan/freeview-rust/ff-scripts/3DMaker_hex.json").unwrap();
        let scripts: serde_json::Value = serde_json::from_str(&func_hex).unwrap();
        
        let func_bytes = hex::decode(scripts["FUNC_16000"].as_str().unwrap()).unwrap();
        let oper_bytes = hex::decode(scripts["OPER_16000"].as_str().unwrap()).unwrap();
        let parm_bytes = hex::decode(scripts["PARM_16"].as_str().unwrap()).unwrap();
        let synm_bytes = hex::decode(scripts["SYNM_16000"].as_str().unwrap()).unwrap();

        // Test parsing
        let vm = Ffvm::new(&func_bytes, &oper_bytes, &parm_bytes, &synm_bytes).unwrap();
        println!("VM created successfully!");
        println!("Functions: {}", vm.functions.len());
        println!("Operations: {}", vm.operations.len());
        println!("Parameters: {}", vm.parameters.len());
        println!("Symbols: {}", vm.symbols.len());

        // List some functions
        for name in vm.functions.keys().take(20) {
            println!("  Func: {}", name);
        }

        // List some operations
        for (name, op) in vm.operations.iter().take(10) {
            println!("  Oper: {} (flags=0x{:04x}, code_len={})", name, op.flags, op.code.len());
        }

        // List symbols
        for (name, idx) in vm.symbols.iter().take(20) {
            println!("  Sym: {} -> {}", name, idx);
        }
    }
}
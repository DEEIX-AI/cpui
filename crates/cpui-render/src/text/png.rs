//! PNG decoding for the bitmap glyphs of emoji fonts.

/// Largest decoded image accepted, in pixels: far above any glyph strike.
const MAX_PIXELS: usize = 4096 * 4096;

/// Decodes a PNG of any color type and bit depth, interlaced or not, to its size and straight
/// 8-bit RGBA. `None` if it is malformed or too large.
pub(crate) fn decode(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut chunks = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut header = None;
    let mut palette: &[u8] = &[];
    let mut transparency: &[u8] = &[];
    let mut compressed = Vec::new();
    while chunks.len() >= 12 {
        let len = u32::from_be_bytes(chunks[..4].try_into().ok()?) as usize;
        let kind = &chunks[4..8];
        let data = chunks.get(8..8usize.checked_add(len)?)?;
        match kind {
            b"IHDR" => header = Some(Header::read(data)?),
            b"PLTE" => palette = data,
            b"tRNS" => transparency = data,
            b"IDAT" => compressed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        // Data, then a CRC.
        chunks = chunks.get(12 + len..)?;
    }
    let header = header?;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&compressed).ok()?;
    let (width, height) = (header.width as usize, header.height as usize);
    let mut rgba = vec![0; width * height * 4];
    let mut rest = &raw[..];
    for pass in header.passes() {
        let (columns, rows) = pass.size(width, height);
        if columns == 0 || rows == 0 {
            continue;
        }
        let stride = (columns * header.bits_per_pixel()).div_ceil(8);
        let image = rest.get(..(stride + 1) * rows)?;
        rest = &rest[image.len()..];
        let mut previous = vec![0; stride];
        let mut line = vec![0; stride];
        for (row, scanline) in image.chunks_exact(stride + 1).enumerate() {
            line.copy_from_slice(&scanline[1..]);
            unfilter(scanline[0], &mut line, &previous, header.bytes_per_pixel())?;
            for column in 0..columns {
                let (x, y) = pass.at(column, row);
                let pixel = header.pixel(&line, column, palette, transparency)?;
                rgba[(y * width + x) * 4..][..4].copy_from_slice(&pixel);
            }
            std::mem::swap(&mut line, &mut previous);
        }
    }
    Some((header.width, header.height, rgba))
}

struct Header {
    width: u32,
    height: u32,
    depth: u8,
    color: u8,
    interlaced: bool,
}

impl Header {
    fn read(data: &[u8]) -> Option<Header> {
        let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
        let header = Header {
            width: number(0)?,
            height: number(4)?,
            depth: *data.get(8)?,
            color: *data.get(9)?,
            interlaced: *data.get(12)? == 1,
        };
        let valid = match header.color {
            0 => matches!(header.depth, 1 | 2 | 4 | 8 | 16),
            3 => matches!(header.depth, 1 | 2 | 4 | 8),
            2 | 4 | 6 => matches!(header.depth, 8 | 16),
            _ => false,
        };
        let pixels = (header.width as usize).checked_mul(header.height as usize)?;
        (valid && header.width > 0 && pixels <= MAX_PIXELS).then_some(header)
    }

    fn channels(&self) -> usize {
        match self.color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels() * usize::from(self.depth)
    }

    /// The byte distance to the pixel a filter refers to: at least one.
    fn bytes_per_pixel(&self) -> usize {
        self.bits_per_pixel().div_ceil(8)
    }

    fn passes(&self) -> &'static [Pass] {
        if self.interlaced {
            &ADAM7
        } else {
            &[Pass::WHOLE]
        }
    }

    /// Pixel `column` of an unfiltered `line`, as straight RGBA.
    fn pixel(&self, line: &[u8], column: usize, palette: &[u8], alpha: &[u8]) -> Option<[u8; 4]> {
        let depth = usize::from(self.depth);
        // A sample: the high byte of 16 bits, or bits scaled to 8.
        let sample = |index: usize| -> Option<u16> {
            if depth == 16 {
                let at = index * 2;
                return Some(u16::from_be_bytes([*line.get(at)?, *line.get(at + 1)?]));
            }
            let bit = index * depth;
            let byte = *line.get(bit / 8)?;
            Some(u16::from(byte >> (8 - depth - bit % 8)) & ((1 << depth) - 1))
        };
        let channels = self.channels();
        let first = column * channels;
        let to_8 = |value: u16| match depth {
            16 => (value >> 8) as u8,
            _ => (u32::from(value) * 255 / ((1 << depth) - 1)) as u8,
        };
        // `tRNS` gives one transparent color for gray and RGB images, in their bit depth.
        let keyed = |values: &[u16]| {
            let key = alpha.as_chunks::<2>().0.iter().map(|&b| u16::from_be_bytes(b));
            alpha.len() == values.len() * 2 && key.eq(values.iter().copied())
        };
        Some(match self.color {
            0 => {
                let gray = sample(first)?;
                let a = if keyed(&[gray]) { 0 } else { 255 };
                let g = to_8(gray);
                [g, g, g, a]
            }
            2 => {
                let rgb = [sample(first)?, sample(first + 1)?, sample(first + 2)?];
                let a = if keyed(&rgb) { 0 } else { 255 };
                [to_8(rgb[0]), to_8(rgb[1]), to_8(rgb[2]), a]
            }
            3 => {
                let index = usize::from(sample(first)?);
                let rgb = palette.get(index * 3..index * 3 + 3)?;
                [
                    rgb[0],
                    rgb[1],
                    rgb[2],
                    alpha.get(index).copied().unwrap_or(255),
                ]
            }
            4 => {
                let g = to_8(sample(first)?);
                [g, g, g, to_8(sample(first + 1)?)]
            }
            _ => [
                to_8(sample(first)?),
                to_8(sample(first + 1)?),
                to_8(sample(first + 2)?),
                to_8(sample(first + 3)?),
            ],
        })
    }
}

/// Reverses the filter `kind` of `line` in place, given the unfiltered line above.
fn unfilter(kind: u8, line: &mut [u8], above: &[u8], step: usize) -> Option<()> {
    for at in 0..line.len() {
        let left = if at >= step { line[at - step] } else { 0 };
        let up = above[at];
        let corner = if at >= step { above[at - step] } else { 0 };
        let predicted = match kind {
            0 => 0,
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => paeth(left, up, corner),
            _ => return None,
        };
        line[at] = line[at].wrapping_add(predicted);
    }
    Some(())
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let estimate = i16::from(left) + i16::from(up) - i16::from(corner);
    let distance = |value: u8| (estimate - i16::from(value)).abs();
    let (a, b, c) = (distance(left), distance(up), distance(corner));
    if a <= b && a <= c {
        left
    } else if b <= c {
        up
    } else {
        corner
    }
}

/// The pixels of one pass: every `step` from `start`, in columns and rows.
struct Pass {
    start: (usize, usize),
    step: (usize, usize),
}

impl Pass {
    const WHOLE: Pass = Pass {
        start: (0, 0),
        step: (1, 1),
    };

    /// The pass's columns and rows in an image of `width` × `height`.
    fn size(&self, width: usize, height: usize) -> (usize, usize) {
        let count =
            |length: usize, start: usize, step: usize| length.saturating_sub(start).div_ceil(step);
        (
            count(width, self.start.0, self.step.0),
            count(height, self.start.1, self.step.1),
        )
    }

    /// The image position of pixel `column` of pass row `row`.
    fn at(&self, column: usize, row: usize) -> (usize, usize) {
        (
            self.start.0 + column * self.step.0,
            self.start.1 + row * self.step.1,
        )
    }
}

const ADAM7: [Pass; 7] = [
    Pass {
        start: (0, 0),
        step: (8, 8),
    },
    Pass {
        start: (4, 0),
        step: (8, 8),
    },
    Pass {
        start: (0, 4),
        step: (4, 8),
    },
    Pass {
        start: (2, 0),
        step: (4, 4),
    },
    Pass {
        start: (0, 2),
        step: (2, 4),
    },
    Pass {
        start: (1, 0),
        step: (2, 2),
    },
    Pass {
        start: (0, 1),
        step: (1, 2),
    },
];

#[cfg(test)]
mod tests;

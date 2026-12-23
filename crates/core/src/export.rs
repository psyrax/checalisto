//! Excel and CSV files for payroll.

use crate::{
    Error, Result,
    model::{Settings, Stamp},
    report::{Report, hhmm},
};
use rust_xlsxwriter::{Format, Workbook, Worksheet};
use std::{io::Write, path::Path};

const DETAIL: [&str; 17] = [
    "Fecha", "Nombre", "Puesto", "CURP", "Entrada", "Salida", "Tiempo total", "Descanso", "Tiempo neto",
    "Horas netas (decimal)", "Horas programadas", "Retardo (min)", "Salida anticipada (min)", "Estado",
    "Día de salida", "Observaciones", "Consultorio",
];

/// Spreadsheets run text starting with these as a formula.
fn safe(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() }
}

fn detail_rows(r: &Report, cfg: &Settings) -> Vec<[String; 17]> {
    let time = |t: Option<Stamp>| t.map(|t| t.hm()).unwrap_or_default();
    r.rows
        .iter()
        .map(|x| {
            [
                x.date.format("%Y-%m-%d").to_string(),
                safe(&x.employee.name),
                safe(&x.employee.position),
                safe(&x.employee.curp),
                time(x.start),
                time(x.end),
                hhmm(x.gross_secs),
                hhmm(x.break_secs),
                hhmm(x.net_secs),
                format!("{:.2}", x.net_secs as f64 / 3600.0),
                format!("{:.2}", x.scheduled_min as f64 / 60.0),
                x.late_min.to_string(),
                x.early_min.to_string(),
                x.status.label().to_string(),
                x.end.map(|t| t.date().format("%Y-%m-%d").to_string()).unwrap_or_default(),
                safe(&x.remarks()),
                safe(&cfg.clinic_name),
            ]
        })
        .collect()
}

/// Writes to a temporary name first, so a full disk never leaves half a report behind.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let done = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()))
        .and_then(|_| std::fs::rename(&tmp, path));
    done.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        match Error::from(e) {
            Error::DiskFull => Error::DiskFull,
            _ => Error::invalid("No se pudo guardar el archivo. Si lo tienes abierto en Excel, ciérralo e intenta otra vez."),
        }
    })
}

pub fn csv(r: &Report, cfg: &Settings, path: &Path) -> Result<()> {
    // The BOM makes Excel read accents correctly.
    let mut w = csv::Writer::from_writer(b"\xEF\xBB\xBF".to_vec());
    w.write_record(DETAIL)?;
    for row in detail_rows(r, cfg) {
        w.write_record(&row)?;
    }
    let bytes = w.into_inner().map_err(|e| Error::Io(e.into_error()))?;
    write_whole(path, &bytes)
}

pub fn xlsx(r: &Report, cfg: &Settings, now: Stamp, path: &Path) -> Result<()> {
    let bold = Format::new().set_bold();
    let head = Format::new().set_bold().set_background_color("#DCEBE8").set_text_wrap();
    let hours = Format::new().set_num_format("0.00");
    let mut book = Workbook::new();

    let title = |s: &mut Worksheet, what: &str| -> Result<()> {
        s.write_with_format(0, 0, format!("{} — {what}", cfg.clinic_name), &bold)?;
        let period = format!("Del {} al {}", r.from.format("%d/%m/%Y"), r.to.format("%d/%m/%Y"));
        s.write(1, 0, format!("{period}. Generado el {}. RFC o registro patronal: {}", now.dmy_hm(), cfg.employer_id))?;
        Ok(())
    };

    let s = book.add_worksheet().set_name("Resumen")?;
    title(s, "Resumen de asistencia")?;
    let cols = [
        "Nombre", "Puesto", "CURP", "Días con registro", "Tiempo total (h)", "Descansos (h)", "Tiempo neto (h)",
        "Horas programadas", "Retardos", "Minutos de retardo", "Faltas", "Turnos incompletos",
    ];
    for (c, h) in cols.iter().enumerate() {
        s.write_with_format(3, c as u16, *h, &head)?;
    }
    for (i, x) in r.summaries.iter().enumerate() {
        let row = i as u32 + 4;
        s.write(row, 0, &x.employee.name)?;
        s.write(row, 1, &x.employee.position)?;
        s.write(row, 2, &x.employee.curp)?;
        s.write(row, 3, x.days)?;
        let h = [x.gross_secs, x.break_secs, x.net_secs, x.scheduled_min * 60];
        for (k, v) in h.iter().enumerate() {
            s.write_with_format(row, 4 + k as u16, *v as f64 / 3600.0, &hours)?;
        }
        for (k, v) in [x.late_count, x.late_min, x.absences, x.incomplete].iter().enumerate() {
            s.write(row, 8 + k as u16, *v)?;
        }
    }
    s.set_column_width(0, 30)?.set_column_width(1, 18)?.set_column_width(2, 22)?;
    s.set_freeze_panes(4, 1)?;
    let note = r.summaries.len() as u32 + 5;
    s.write(note, 0, "Los turnos incompletos cuentan 0 horas hasta que administración captura la marca que falta.")?;
    s.write(note + 1, 0, "Este reporte no calcula horas extra ni pagos.")?;

    let s = book.add_worksheet().set_name("Detalle")?;
    title(s, "Detalle por turno")?;
    for (c, h) in DETAIL.iter().enumerate() {
        s.write_with_format(3, c as u16, *h, &head)?;
    }
    for (i, row) in detail_rows(r, cfg).iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            let (line, col) = (i as u32 + 4, c as u16);
            // Decimal hours and minutes go in as numbers so they can be added up.
            match v.parse::<f64>() {
                Ok(n) if (9..=12).contains(&c) => s.write_with_format(line, col, n, &hours)?,
                _ => s.write(line, col, v)?,
            };
        }
    }
    s.set_column_width(0, 12)?.set_column_width(1, 30)?.set_column_width(3, 22)?.set_column_width(15, 36)?;
    s.set_freeze_panes(4, 2)?;

    write_whole(path, &book.save_to_buffer()?)
}

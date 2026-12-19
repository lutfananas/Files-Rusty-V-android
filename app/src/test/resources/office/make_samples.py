import sys, datetime, io
from PIL import Image, ImageDraw
out = sys.argv[1]
img = io.BytesIO()
im = Image.new("RGB", (480, 270), (10, 132, 255)); d = ImageDraw.Draw(im); d.ellipse((150, 40, 330, 220), fill=(255, 204, 0)); im.save(img, "PNG")

from docx import Document
from docx.shared import Pt, RGBColor, Inches
doc = Document()
doc.add_heading("Laporan Kuartal III", 0)
p = doc.add_paragraph("Ini paragraf biasa dengan "); r = p.add_run("teks tebal"); r.bold = True
p.add_run(", "); r = p.add_run("miring"); r.italic = True; p.add_run(" dan "); r = p.add_run("berwarna merah"); r.font.color.rgb = RGBColor(0xC0, 0, 0)
p.add_run(". <script>alert(1)</script> harus tampil sebagai teks.")
doc.add_heading("Ringkasan", 1)
for t in ["Penjualan naik 12%", "Biaya turun", "Pelanggan baru: 340"]: doc.add_paragraph(t, style="List Bullet")
for t in ["Langkah pertama", "Langkah kedua", "Langkah ketiga"]: doc.add_paragraph(t, style="List Number")
doc.add_heading("Tabel", 2)
t = doc.add_table(rows=3, cols=3); t.style = "Table Grid"
for i, row in enumerate([["Produk", "Unit", "Harga"], ["Kopi", "120", "Rp25.000"], ["Teh", "80", "Rp18.000"]]):
    for j, v in enumerate(row): t.cell(i, j).text = v
a = t.cell(0, 0).merge(t.cell(0, 1)); a.text = "Produk & Unit"
doc.add_picture(io.BytesIO(img.getvalue()), width=Inches(3))
doc.add_paragraph("Akhir dokumen.")
doc.save(f"{out}/laporan.docx")

import openpyxl
from openpyxl.styles import Font, PatternFill
wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Penjualan"
ws.append(["Tanggal", "Produk", "Jumlah", "Harga", "Total", "Margin"])
for c in ws[1]: c.font = Font(bold=True); c.fill = PatternFill("solid", fgColor="D9E1F2")
rows = [(datetime.date(2026, 12, 1), "Kopi", 12, 25000.5, None, 0.125), (datetime.date(2026, 12, 2), "Teh <b>", 8, 18000, None, 0.2), (datetime.date(2026, 12, 3), "Susu", 1500, 12000, None, 0.07)]
for i, r in enumerate(rows, start=2):
    ws.append(list(r)); ws.cell(i, 5).value = r[2] * r[3]
    ws.cell(i, 1).number_format = "yyyy-mm-dd"; ws.cell(i, 4).number_format = '"Rp"#,##0'; ws.cell(i, 5).number_format = "#,##0.00"; ws.cell(i, 6).number_format = "0.0%"
ws.merge_cells("A6:C6"); ws["A6"] = "Catatan gabungan"
ws.column_dimensions["B"].width = 24
ws2 = wb.create_sheet("Ringkas"); ws2["A1"] = "Total"; ws2["B1"] = 1234567.891; ws2["A2"] = "Benar"; ws2["B2"] = True
wb.save(f"{out}/penjualan.xlsx")

from pptx import Presentation
from pptx.util import Inches, Pt
from pptx.dml.color import RGBColor
prs = Presentation(); prs.slide_width = Inches(13.333); prs.slide_height = Inches(7.5)
s = prs.slides.add_slide(prs.slide_layouts[0]); s.shapes.title.text = "Rencana 2027"; s.placeholders[1].text = "rustyfiles · iShareXO"
s = prs.slides.add_slide(prs.slide_layouts[1]); s.shapes.title.text = "Agenda"
tf = s.placeholders[1].text_frame; tf.text = "Pembukaan"
for t, l in [("Hasil kuartal", 0), ("Penjualan", 1), ("Rencana", 0)]: p = tf.add_paragraph(); p.text = t; p.level = l
s = prs.slides.add_slide(prs.slide_layouts[6])
box = s.shapes.add_shape(1, Inches(0.6), Inches(0.6), Inches(5), Inches(2)); box.text_frame.text = "Bentuk berisi"
box.fill.solid(); box.fill.fore_color.rgb = RGBColor(0x0A, 0x84, 0xFF)
tb = s.shapes.add_textbox(Inches(7), Inches(0.8), Inches(5), Inches(1)); tb.text_frame.text = "Kotak teks 28pt"; tb.text_frame.paragraphs[0].runs[0].font.size = Pt(28)
s.shapes.add_picture(io.BytesIO(img.getvalue()), Inches(0.6), Inches(3.2), Inches(5.3))
tbl = s.shapes.add_table(3, 2, Inches(7), Inches(3.2), Inches(5.5), Inches(2)).table
for i, row in enumerate([["Kuartal", "Nilai"], ["Q1", "10"], ["Q2", "14"]]):
    for j, v in enumerate(row): tbl.cell(i, j).text = v
prs.save(f"{out}/rencana.pptx")

from odf.opendocument import OpenDocumentText, OpenDocumentSpreadsheet
from odf.text import H, P, List, ListItem
from odf.table import Table, TableRow, TableCell
o = OpenDocumentText(); o.text.addElement(H(outlinelevel=1, text="Dokumen ODT")); o.text.addElement(P(text="Paragraf OpenDocument."))
l = List(); it = ListItem(); it.addElement(P(text="Butir satu")); l.addElement(it); o.text.addElement(l); o.save(f"{out}/catatan.odt")
o = OpenDocumentSpreadsheet(); t = Table(name="Data")
for row in [["Nama", "Nilai"], ["A", "1"], ["B", "2"]]:
    tr = TableRow()
    for v in row:
        tc = TableCell(valuetype="float", value=v) if v.isdigit() else TableCell(); tc.addElement(P(text=v)); tr.addElement(tc)
    t.addElement(tr)
o.spreadsheet.addElement(t); o.save(f"{out}/data.ods")
open(f"{out}/kontak.csv", "w").write('nama;kota;umur\n"Budi, S.";Jakarta;30\nAni;"Bandung ""Kota Kembang""";27\n')
print("ok")

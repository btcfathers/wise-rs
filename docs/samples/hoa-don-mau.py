# Mẫu hoá đơn bán hàng WISE — một thiết kế chung cho A4 và A5 (anh duyệt 30/12/2026).
# Dữ liệu giả 100%. Chạy script này tạo a4.html/a5.html, in PDF bằng trình duyệt
# (Chrome headless --print-to-pdf --no-pdf-header-footer). Không VAT, không mã số thuế.
import pathlib
TEMPLATE = """<!doctype html><html lang="vi"><head><meta charset="utf-8"><style>
@page {{ size: {w}mm {h}mm; margin: 0; }}
* {{ box-sizing: border-box; margin:0; padding:0; }}
body {{ font-family: "Noto Sans", sans-serif; background:#FAF5EA; color:#263238; width:{w}mm; height:{h}mm; padding:{pad}mm; -webkit-print-color-adjust:exact; print-color-adjust:exact; }}
.badge {{ display:inline-block; border:1.2px solid #C0392B; color:#C0392B; font-weight:700; font-size:{badge}pt; letter-spacing:.12em; padding:2px 8px; border-radius:3px; }}
.head {{ display:flex; justify-content:space-between; align-items:flex-start; border-bottom:2.5px solid #0E7C7B; padding-bottom:{gap}mm; }}
h1 {{ color:#0E7C7B; font-size:{title}pt; letter-spacing:.06em; line-height:1.05; }}
.sub {{ color:#5D6D7E; font-size:{small}pt; margin-top:2mm; }}
.meta {{ text-align:right; font-size:{body}pt; line-height:1.7; }}
.meta b {{ color:#0E7C7B; }}
.cols {{ display:flex; gap:{gap2}mm; margin:{gap}mm 0; }}
.col {{ flex:1; background:#FFFFFF; border:1px solid #E5DCC8; border-radius:3mm; padding:{cell}mm; }}
.col h2 {{ color:#0E7C7B; font-size:{small}pt; letter-spacing:.14em; text-transform:uppercase; margin-bottom:2mm; }}
.col .name {{ font-weight:700; font-size:{body}pt; margin-bottom:1mm; }}
.col p {{ font-size:{small}pt; color:#455A64; line-height:1.55; }}
table {{ width:100%; border-collapse:collapse; background:#fff; border-radius:3mm; overflow:hidden; }}
th {{ background:#0E7C7B; color:#fff; font-size:{small}pt; letter-spacing:.08em; text-transform:uppercase; padding:{cell}mm; text-align:left; }}
th.r, td.r {{ text-align:right; }} th.c, td.c {{ text-align:center; }}
td {{ font-size:{body}pt; padding:{cell}mm; border-bottom:1px solid #EEE3CF; vertical-align:top; }}
td .wh {{ display:block; font-size:{tiny}pt; color:#78909C; margin-top:1mm; }}
tr:last-child td {{ border-bottom:none; }}
.totals {{ margin-left:auto; width:{totw}%; margin-top:{gap}mm; font-size:{body}pt; }}
.totals .row {{ display:flex; justify-content:space-between; padding:1.6mm 0; border-bottom:1px dashed #D8CBAE; }}
.totals .grand {{ border-bottom:none; align-items:baseline; padding-top:3mm; }}
.totals .grand span:first-child {{ font-weight:700; letter-spacing:.1em; text-transform:uppercase; font-size:{small}pt; color:#455A64; }}
.totals .grand span:last-child {{ color:#0E7C7B; font-weight:800; font-size:{grand}pt; }}
.words {{ font-size:{small}pt; font-style:italic; color:#455A64; margin-top:2mm; text-align:right; }}
.sign {{ display:flex; gap:{gap2}mm; margin-top:{gap}mm; text-align:center; font-size:{small}pt; }}
.sign div {{ flex:1; }} .sign b {{ display:block; margin-bottom:{sign}mm; }}
.foot {{ margin-top:{gap}mm; border-top:1px solid #E5DCC8; padding-top:3mm; text-align:center; font-size:{tiny}pt; color:#78909C; line-height:1.6; }}
</style></head><body>
<div class="head"><div><h1>HOÁ ĐƠN</h1><div class="sub">Hoá đơn bán hàng</div></div>
<div class="meta"><span class="badge">MẪU · DỮ LIỆU GIẢ</span><br>Ngày lập: <b>30/12/2026</b><br>Số hoá đơn: <b>HD-MẪU-001</b></div></div>
<div class="cols">
<div class="col"><h2>Hoá đơn cho</h2><div class="name">Khách hàng mẫu</div><p>Địa chỉ: (địa chỉ khách hàng)<br>Điện thoại: (số điện thoại)</p></div>
<div class="col"><h2>Thanh toán cho</h2><div class="name">[Tên đơn vị bán — cấu hình]</div><p>Địa chỉ: [địa chỉ đơn vị bán]<br>Điện thoại: [số điện thoại] · Tài khoản: [số tài khoản]</p></div>
</div>
<table><tr><th>Mô tả</th><th class="c">Số lượng</th><th class="r">Đơn giá</th><th class="r">Thành tiền</th></tr>
<tr><td>Ống PVC phi 21<span class="wh">Kho xuất: Kho ống nhựa (mẫu)</span></td><td class="c">20 cây</td><td class="r">68.000</td><td class="r">1.360.000</td></tr>
<tr><td>Dây điện đôi 2 × 1,5 mm²<span class="wh">Kho xuất: Kho dây điện (mẫu)</span></td><td class="c">2 cuộn</td><td class="r">485.000</td><td class="r">970.000</td></tr>
<tr><td>Bộ vòi sen tắm<span class="wh">Kho xuất: Kho thiết bị vệ sinh (mẫu)</span></td><td class="c">1 bộ</td><td class="r">1.250.000</td><td class="r">1.250.000</td></tr>
<tr><td>Keo dán ống PVC<span class="wh">Kho xuất: Kho ống nhựa (mẫu)</span></td><td class="c">5 hộp</td><td class="r">35.000</td><td class="r">175.000</td></tr>
</table>
<div class="totals">
<div class="row"><span>Cộng tiền hàng</span><span>3.755.000 đ</span></div>
<div class="row"><span>Chiết khấu</span><span>−55.000 đ</span></div>
<div class="row grand"><span>Tổng cộng</span><span>3.700.000 đ</span></div>
<div class="row"><span>Đã thanh toán</span><span>2.000.000 đ</span></div>
<div class="row"><span>Còn nợ</span><span>1.700.000 đ</span></div>
</div>
<div class="words">Bằng chữ: Ba triệu bảy trăm nghìn đồng.</div>
<div class="sign"><div><b>Người mua hàng</b>(Ký, ghi rõ họ tên)</div><div><b>Người bán hàng</b>(Ký, ghi rõ họ tên)</div></div>
<div class="foot">[Tên đơn vị bán — cấu hình] · [Địa chỉ] · [Điện thoại]<br>Cảm ơn quý khách. Mẫu hoá đơn bán hàng — dữ liệu giả, không có giá trị thanh toán.</div>
</body></html>"""
sizes = {
 "a4": dict(w=210,h=297,pad=14,gap=7,gap2=8,cell=3.2,title=34,body=11,small=9.5,tiny=8,badge=9,grand=24,totw=46,sign=18),
 "a5": dict(w=148,h=210,pad=9,gap=4.5,gap2=5,cell=2.2,title=25,body=8.5,small=7.5,tiny=6.5,badge=7.5,grand=17,totw=52,sign=12),
}
out = pathlib.Path(__file__).parent
for name, cfg in sizes.items():
    (out/f"{name}.html").write_text(TEMPLATE.format(**cfg), encoding="utf-8")
print("ok")

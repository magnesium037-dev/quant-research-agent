"""Shared offline fixture definitions for the Python↔Rust differential (no network).

Covers the `_parse` branches, limits, failures, HTML/TXT/Markdown/PDF, and the
`tests/test_materials.py` scenarios. PDFs are generated locally (no downloads).
"""

import io


def make_text_pdf(pages_text):
    """Minimal valid PDF with Helvetica text pages (standard-14 font, no embedding)."""
    objs = []

    def add(data):
        objs.append(data)
        return len(objs)

    catalog_id = add(b"")
    pages_id = add(b"")
    font_id = add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    page_ids = []
    for text in pages_text:
        stream = b"BT /F1 18 Tf 72 720 Td (" + text + b") Tj ET"
        cid = add(
            b"<< /Length "
            + str(len(stream)).encode()
            + b" >>\nstream\n"
            + stream
            + b"\nendstream"
        )
        pid = add(
            b"<< /Type /Page /Parent "
            + str(pages_id).encode()
            + b" 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 "
            + str(font_id).encode()
            + b" 0 R >> >> /Contents "
            + str(cid).encode()
            + b" 0 R >>"
        )
        page_ids.append(pid)
    kids = b" ".join(str(p).encode() + b" 0 R" for p in page_ids)
    objs[catalog_id - 1] = b"<< /Type /Catalog /Pages " + str(pages_id).encode() + b" 0 R >>"
    objs[pages_id - 1] = (
        b"<< /Type /Pages /Kids ["
        + kids
        + b"] /Count "
        + str(len(page_ids)).encode()
        + b" >>"
    )
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = [0]
    for i, obj in enumerate(objs, 1):
        offsets.append(len(out))
        out += str(i).encode() + b" 0 obj\n" + obj + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 " + str(len(objs) + 1).encode() + b"\n0000000000 65535 f \n"
    for off in offsets[1:]:
        out += ("%010d 00000 n \n" % off).encode()
    out += (
        b"trailer\n<< /Size "
        + str(len(objs) + 1).encode()
        + b" /Root "
        + str(catalog_id).encode()
        + b" 0 R >>\nstartxref\n"
        + str(xref).encode()
        + b"\n%%EOF\n"
    )
    return bytes(out)


def make_blank_pdf(pages=1):
    from pypdf import PdfWriter

    writer = PdfWriter()
    for _ in range(pages):
        writer.add_blank_page(width=100, height=100)
    buffer = io.BytesIO()
    writer.write(buffer)
    return buffer.getvalue()


def make_encrypted_pdf(user_password=""):
    from pypdf import PdfWriter

    writer = PdfWriter()
    writer.add_blank_page(width=100, height=100)
    writer.encrypt(user_password=user_password, owner_password="owner-secret")
    buffer = io.BytesIO()
    writer.write(buffer)
    return buffer.getvalue()


def _case(name, body, content_type, location, **limits):
    case = {
        "name": name,
        "body": body,
        "content_type": content_type,
        "location": location,
    }
    if limits:
        case["limits"] = limits
    return case


def parse_cases():
    cases = []
    add = cases.append

    # ---------- HTML: structure, selection, warnings, source_type ----------
    add(_case(
        "html_source_test",
        b"<html><title>T</title><script>bad</script><article><p>Fact</p><p>Opinion</p></article></html>",
        "text/html", "https://xueqiu.com/a",
    ))
    add(_case(
        "html_nested_tags",
        b"<html><body><article><h1>Head</h1><p>one <b>bold</b> end</p><ul><li>item1</li>"
        b"<li>item2<p>nested p</p></li></ul><h4>ignored</h4><table><tr><td>cell</td></tr></table>"
        b"<div>divtext</div><blockquote>quote</blockquote><pre>pre</pre></article></body></html>",
        "text/html", "https://example.com/nested.html",
    ))
    add(_case(
        "html_main_fallback",
        b"<html><head><title>Main T</title></head><body><nav><p>navp</p></nav>"
        b"<main><p>main1</p><h2>h2</h2></main><p>outside</p></body></html>",
        "text/html", "https://example.com/main.html",
    ))
    add(_case(
        "html_body_fallback",
        b"<html><body><header><p>hp</p></header><p>a</p><footer><p>fp</p></footer>"
        b"<noscript><p>ns</p></noscript><style>p{}</style></body></html>",
        "text/html", "https://example.com/body.html",
    ))
    add(_case(
        "html_article_beats_main",
        b"<html><body><main><p>main</p></main><article><p>art</p></article></body></html>",
        "text/html", "https://example.com/am.html",
    ))
    add(_case(
        "html_empty_paragraph_numbering",
        b"<html><body><p> </p><p>real</p><p></p><h3>  </h3><p>last</p></body></html>",
        "text/html", "https://example.com/e.html",
    ))
    add(_case(
        "html_no_paragraphs",
        b"<html><title>T</title><body><div>only div</div></body></html>",
        "text/html", "https://example.com/no.html",
    ))
    add(_case(
        "html_empty_title",
        b"<html><head><title>  </title></head><body><p>x</p></body></html>",
        "text/html", "https://example.com/et.html",
    ))
    add(_case(
        "html_no_title_trailing_slash",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://example.com/dir/",
    ))
    add(_case(
        "html_no_title_root",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://example.com",
    ))
    add(_case(
        "html_text_whitespace_comments_nbsp",
        b"<html><body><p>  x\n y  </p><p>a<!-- hidden -->b</p><p>a&nbsp;b &amp; c</p>"
        b"<p>a<b>b</b>c</p><p>tail\r\nspace</p></body></html>",
        "text/html", "https://example.com/s.html",
    ))
    add(_case(
        "html_guba_community",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://guba.eastmoney.com/news,1.html",
    ))
    add(_case(
        "html_xueqiu_subdomain",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://a.b.xueqiu.com/x",
    ))
    add(_case(
        "html_not_xueqiu",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://notxueqiu.com/x",
    ))
    add(_case(
        "html_xhtml_mime",
        b"<html><body><p>x</p></body></html>",
        "application/xhtml+xml", "https://example.com/x",
    ))
    add(_case(
        "html_suffix_with_plain_mime",
        b"<html><body><p>x</p></body></html>",
        "text/plain", "https://example.com/x.html",
    ))
    add(_case(
        "html_mime_with_txt_suffix",
        b"<html><body><p>x</p></body></html>",
        "text/html", "https://example.com/x.txt",
    ))
    add(_case(
        "html_upper_scheme_is_not_remote",
        b"<html><body><p>x</p></body></html>",
        "text/html", "HTTP://example.com/a",
    ))
    add(_case(
        "html_empty_document",
        b"",
        "text/html", "https://example.com/empty.html",
    ))
    add(_case(
        "html_script_style_only",
        b"<html><body><script>var x=1;</script><style>p{}</style></body></html>",
        "text/html", "https://example.com/script.html",
    ))

    # ---------- HTML: byte decoding ----------
    add(_case(
        "html_utf8_no_meta",
        "<html><body><p>中文 段落</p></body></html>".encode("utf-8"),
        "text/html", "https://example.com/utf8.html",
    ))
    add(_case(
        "html_utf8_bom",
        b"\xef\xbb\xbf<html><title>BOM \xe4\xb8\xad</title><body><p>BOM \xe4\xb8\xad</p></body></html>",
        "text/html", "https://example.com/bom.html",
    ))
    add(_case(
        "html_gbk_meta",
        ("<html><head><meta charset='gbk'></head><body><p>中文</p></body></html>").encode("gbk"),
        "text/html", "https://example.com/gbk.html",
    ))
    add(_case(
        "html_gbk_http_equiv",
        ("<html><head><meta http-equiv='Content-Type' content='text/html; charset=gbk'></head>"
         "<body><p>中文</p></body></html>").encode("gbk"),
        "text/html", "https://example.com/gbk2.html",
    ))
    add(_case(
        "html_utf16_bom",
        "<html><title>x</title><body><p>中文</p></body></html>".encode("utf-16"),
        "text/html", "https://example.com/utf16.html",
    ))
    add(_case(
        "html_latin1_no_meta",
        b"<html><body><p>caf\xe9</p></body></html>",
        "text/html", "https://example.com/latin1.html",
    ))

    # ---------- text / Markdown ----------
    add(_case(
        "text_basic_paragraphs",
        b"First paragraph.\n\nSecond paragraph.\n\nThird.",
        "text/plain", "https://example.com/doc.txt",
    ))
    add(_case(
        "text_crlf_and_cr",
        b"one\r\n\r\ntwo\rthree\r\rfour",
        "text/plain", "https://example.com/crlf.txt",
    ))
    add(_case(
        "text_utf8_bom",
        b"\xef\xbb\xbfAlpha\n\nBeta",
        "text/plain", "https://example.com/bom.txt",
    ))
    add(_case(
        "text_space_between_newlines_not_split",
        b"one\n \ntwo\n\nthree",
        "text/plain", "https://example.com/space.txt",
    ))
    add(_case(
        "text_blank_blocks_keep_numbering",
        b"\n\none\n\n\n\ntwo\n\n",
        "text/plain", "https://example.com/blank.txt",
    ))
    add(_case(
        "text_whitespace_and_internal",
        b"  leading and trailing  \n\n  a  b  \n\n   \n\nlast",
        "text/plain", "https://example.com/ws.txt",
    ))
    add(_case(
        "text_empty",
        b"",
        "text/plain", "https://example.com/empty.txt",
    ))
    add(_case(
        "text_whitespace_only",
        b"  \n \n   ",
        "text/plain", "https://example.com/ws-only.txt",
    ))
    add(_case(
        "text_markdown_mime",
        b"# Heading\n\n- item",
        "text/markdown", "https://example.com/doc",
    ))
    add(_case(
        "text_mime_with_charset_param",
        b"Hello\n\nWorld",
        "text/plain; charset=utf-8", "https://example.com/doc",
    ))
    add(_case(
        "text_remote_octet_stream_rejected",
        b"plain text bytes",
        "application/octet-stream", "https://example.com/doc.txt",
    ))
    add(_case(
        "text_remote_md_octet_stream_rejected",
        b"# markdown",
        "application/octet-stream", "https://example.com/doc.md",
    ))
    add(_case(
        "text_local_md_empty_mime",
        b"Local markdown\n\nSecond",
        "", "C:\\Research\\note.md",
    ))
    add(_case(
        "text_local_txt_empty_mime",
        b"Local text\n\nSecond",
        "", "C:/Research/note.txt",
    ))
    add(_case(
        "text_invalid_utf8",
        b"ok\xff",
        "text/plain", "https://example.com/bad.txt",
    ))
    add(_case(
        "text_truncated_utf8",
        b"ok\xe4\xb8",
        "text/plain", "https://example.com/trunc.txt",
    ))
    add(_case(
        "text_invalid_continuation",
        b"a\xc3(b",
        "text/plain", "https://example.com/cont.txt",
    ))
    add(_case(
        "unsupported_image_mime",
        b"\x89PNG\r\n\x1a\n",
        "image/png", "https://example.com/x.png",
    ))
    add(_case(
        "unsupported_local_extension",
        b"data",
        "", "C:\\Research\\data.csv",
    ))
    add(_case(
        "html_suffix_on_local_path",
        b"<html><body><p>local html</p></body></html>",
        "", "C:\\Research\\page.html",
    ))
    add(_case(
        "unsupported_with_html_suffix_local_unknown",
        b"plain",
        "application/octet-stream", "C:\\Research\\blob.bin",
    ))

    # ---------- PDFs ----------
    text1 = make_text_pdf([b"Hello World"])
    text2 = make_text_pdf([b"Hello World", b"Second page text"])
    mix = make_text_pdf([b"Only page one", b""])
    mix2 = make_text_pdf([b"", b"Page two"])
    blank1 = make_blank_pdf(1)
    blank2 = make_blank_pdf(2)
    enc_empty = make_encrypted_pdf("")
    enc_secret = make_encrypted_pdf("secret")
    add(_case("pdf_single_text", text1, "application/pdf", "https://example.com/t1.pdf"))
    add(_case("pdf_two_text_pages", text2, "application/pdf", "https://example.com/t2.pdf"))
    add(_case("pdf_text_then_blank", mix, "application/pdf", "https://example.com/mix.pdf"))
    add(_case("pdf_blank_then_text", mix2, "application/pdf", "https://example.com/mix2.pdf"))
    add(_case("pdf_one_blank", blank1, "application/pdf", "https://example.com/blank.pdf"))
    add(_case("pdf_two_blanks", blank2, "application/pdf", "https://example.com/blank2.pdf"))
    add(_case("pdf_encrypted_empty_user", enc_empty, "application/pdf", "https://example.com/enc.pdf"))
    add(_case("pdf_encrypted_secret_user", enc_secret, "application/pdf", "https://example.com/enc2.pdf"))
    add(_case("pdf_corrupt_garbage", b"%PDF-1.4 garbage", "application/pdf", "https://example.com/c.pdf"))
    add(_case("pdf_bad_header_forced_mime", b"not pdf", "application/pdf", "https://example.com/c2.pdf"))
    add(_case("pdf_html_body_forced_mime", b"<html><p>x</p></html>", "application/pdf", "https://example.com/c3.pdf"))
    add(_case("pdf_text_forced_by_suffix", b"plain text", "text/plain", "https://example.com/fake.pdf"))
    add(_case("pdf_html_forced_by_pdf_suffix", b"<html><p>x</p></html>", "text/html", "https://example.com/fake2.pdf"))
    add(_case("pdf_local_suffix", text1, "", "C:\\Research\\report.pdf"))
    add(_case("pdf_magic_in_txt", text1, "", "C:\\Research\\report.txt"))
    add(_case("pdf_magic_in_remote_html", b"%PDF-1.4\n%bad", "text/html", "https://example.com/x.html"))

    # ---------- limits (patched small on both sides) ----------
    add(_case("limit_bytes_exact", b"0123456789", "text/plain", "https://example.com/exact.txt", max_bytes=10))
    add(_case("limit_bytes_over", b"0123456789a", "text/plain", "https://example.com/over.txt", max_bytes=10))
    add(_case("limit_bytes_body_precheck", b"x" * 11, "text/plain", "https://example.com/pre.txt", max_bytes=10))
    add(_case("limit_text_exact", b"a" * 40, "text/plain", "https://example.com/t40.txt", max_text=40))
    add(_case("limit_text_over", b"a" * 41, "text/plain", "https://example.com/t41.txt", max_text=40))
    add(_case("limit_text_two_paragraphs_over", b"a" * 20 + b"\n\n" + b"b" * 21, "text/plain", "https://example.com/t2p.txt", max_text=40))
    add(_case("limit_text_html_over", b"<html><body><p>" + b"a" * 20 + b"</p><p>" + b"b" * 21 + b"</p></body></html>", "text/html", "https://example.com/h41.html", max_text=40))
    add(_case("limit_text_pdf_page_over", make_text_pdf([b"a" * 41]), "application/pdf", "https://example.com/p41.pdf", max_text=40))
    add(_case("limit_text_pdf_exact", make_text_pdf([b"a" * 40]), "application/pdf", "https://example.com/p40.pdf", max_text=40))
    add(_case("limit_bytes_pdf_over", make_text_pdf([b"Hello"]), "application/pdf", "https://example.com/p.pdf", max_bytes=10))
    return cases

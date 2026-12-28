if std::path::Path::new("paste-test").is_file() {let k=std::fs::read_to_string("paste-test").unwrap();
    let item=if k=="f3"{
        ClipboardItem::from(ClipboardEntry::ExternalPaths(ExternalPaths(vec![self.project.root.join("exercise.md"),self.project.root.join("resources")].into())))
    }else{
        let mut picture=image::RgbaImage::from_pixel(180,80,image::Rgba(if k=="f1"{[45,117,209,255]}else{[162,52,39,255]}));
        for x in 12..168 {for y in 35..45 {picture.put_pixel(x,y,image::Rgba([255,255,255,255]))}}
        let mut bytes=std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bytes,image::ImageFormat::Png).unwrap();
        ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png,bytes.into_inner()))
    };
Some(item)}else{cx.read_from_clipboard()}

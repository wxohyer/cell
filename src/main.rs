fn main() {
    println!("Hello, world!");
    let numbers = vec![10, 20, 30, 40, 50];

    // 遍历方式 1：普通 for 循环
    for n in &numbers {
        println!("元素值: {}", n);
    }

    // 遍历方式 2：使用迭代器 + enumerate 获取索引
    for (i, n) in numbers.iter().enumerate() {
        println!("索引 {} => 元素值 {}", i, n);
    }
}

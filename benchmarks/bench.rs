fn fib(n: i64) -> i64 {
    if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
}
fn main() {
    let mut total: i64 = 0;
    let mut i: i64 = 0;
    while i < 20000000 {
        total += i % 7;
        i += 1;
    }
    println!("loop: {}", total);
    println!("fib: {}", fib(28));
}

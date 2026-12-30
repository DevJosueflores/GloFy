public class Bench {
    static long fib(long n) {
        if (n < 2) { return n; }
        return fib(n - 1) + fib(n - 2);
    }
    public static void main(String[] args) {
        long total = 0;
        long i = 0;
        while (i < 20000000) {
            total = total + i % 7;
            i = i + 1;
        }
        System.out.println("loop: " + total);
        System.out.println("fib: " + fib(28));
    }
}

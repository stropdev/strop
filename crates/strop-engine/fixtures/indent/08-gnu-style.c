int
main (int argc, char **argv)
{
  if (argc > 1)
    {
      puts (argv[1]);
      if (argc > 2)
	{
	  puts (argv[2]);
	  if (argc > 3)
	    puts (argv[3]);
	}
    }
  return 0;
}
